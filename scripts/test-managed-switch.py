#!/usr/bin/env python3
"""Exercise Managed gameplay switches against two disposable system OpenSSH endpoints."""

import argparse
import asyncio
import ctypes
import json
import os
import runpy
import socket
import subprocess
import sys
import tempfile
import threading
import time
from contextlib import AsyncExitStack, ExitStack, asynccontextmanager, contextmanager, suppress
from pathlib import Path

from imp_relay.protocol import StateContext, encode_action
from websockets.asyncio.client import connect

SCRIPTS = Path(__file__).resolve().parent
CHECK = runpy.run_path(str(SCRIPTS / "test-managed-check.py"))
Endpoint = runpy.run_path(str(CHECK["ENDPOINT"]))["ProductionEndpoint"]
HOST, ENV = CHECK["HOST"], CHECK["ENV"]
LABELS = ("a", "b")
FORWARD = 8789
DEADLINE = 20
ALIAS_A = "imp-switch-a"
REJECTED_ALIAS = "imp-switch-rejected"
OFFLINE_ALIAS = "imp-switch-offline"


def write_ssh_config(root, servers, *, offline_port=None):
    pins = root / "known_hosts"
    pins.write_text("".join(
        f"[{HOST}]:{servers[label][1]} {' '.join((root / label / 'host_key.pub').read_text().split()[:2])}\n"
        for label in LABELS
    ), encoding="ascii")
    ssh_path = CHECK["ssh_path"]

    def identity(label):
        return f' IdentityFile "{ssh_path(root / label / "client_key")}"\n'

    def alias_entry(alias, label, key, port=None):
        username, server_port, *_ = servers[label]
        entry = f"Host {alias}\n User {username}\n Port {port or server_port}\n{identity(key)}"
        if port is not None:
            entry += f" HostKeyAlias [{HOST}]:{server_port}\n"
        return entry

    # B's key is never authorized by A, even though A's host pin and user are valid.
    aliases = alias_entry(ALIAS_A, "a", "a") + alias_entry(REJECTED_ALIAS, "a", "b")
    hosts = f"{HOST} {ALIAS_A} {REJECTED_ALIAS}"
    if offline_port is not None:
        aliases += alias_entry(OFFLINE_ALIAS, "b", "b", offline_port)
        hosts += f" {OFFLINE_ALIAS}"
    structured = f"Host {HOST}\n" + "".join(map(identity, LABELS))
    config = root / "ssh.config"
    config.write_bytes(f"""{aliases}{structured}Host {hosts}
 HostName {HOST}
 ProxyCommand none
 IdentitiesOnly yes
 IdentityAgent none
 UserKnownHostsFile "{ssh_path(pins)}"
 GlobalKnownHostsFile none
 StrictHostKeyChecking yes
 UpdateHostKeys no
 HostKeyAlgorithms ssh-ed25519
""".encode("utf-8"))
    return config


@contextmanager
def servers_for(root):
    servers, processes, startups = {}, {}, {}
    with ExitStack() as stack:
        image = None
        if os.name != "nt":
            docker = runpy.run_path(str(SCRIPTS / "run-guided-forward-fixture.py"))
            image = docker["build_image"](SCRIPTS.parent / "services" / "relay")
        for label in LABELS:
            folder = root / label
            folder.mkdir()
            if os.name == "nt":
                startup = startups[label] = stack.enter_context(CHECK["report_windows_startup"](folder))
                server = CHECK["windows_server"](
                    folder, startup, listener=lambda proc, label=label: processes.update({label: proc}),
                )
            else:
                CHECK["keygen"](folder / "client_key")
                server = CHECK["docker_server"](folder, jump=False, image=image)
            fixture = servers[label] = stack.enter_context(server)
            if os.name == "nt":
                username, port, _, _, backend = fixture
                # Prove each credential and retain the diagnostic fixture's narrowly scoped ACL handling.
                with CHECK["independent"](folder, username, port, backend, startup):
                    pass
                startup.ready()
        yield servers, processes, startups


def windows_process_tree():
    from ctypes import wintypes

    class ProcessEntry(ctypes.Structure):
        _fields_ = [("size", wintypes.DWORD), ("usage", wintypes.DWORD), ("pid", wintypes.DWORD),
                    ("heap", ctypes.c_size_t), ("module", wintypes.DWORD), ("threads", wintypes.DWORD),
                    ("parent", wintypes.DWORD), ("priority", wintypes.LONG), ("flags", wintypes.DWORD),
                    ("image", wintypes.WCHAR * 260)]

    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    snapshot, first, next_ = kernel.CreateToolhelp32Snapshot, kernel.Process32FirstW, kernel.Process32NextW
    snapshot.argtypes = (wintypes.DWORD, wintypes.DWORD)
    snapshot.restype = wintypes.HANDLE
    for query in (first, next_):
        query.argtypes = (wintypes.HANDLE, ctypes.POINTER(ProcessEntry))
        query.restype = wintypes.BOOL
    kernel.CloseHandle.argtypes = (wintypes.HANDLE,)
    handle = snapshot(2, 0)  # TH32CS_SNAPPROCESS
    if handle == ctypes.c_void_p(-1).value:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        entry = ProcessEntry()
        entry.size = ctypes.sizeof(entry)
        if not first(handle, ctypes.byref(entry)):
            raise ctypes.WinError(ctypes.get_last_error())
        rows = {}
        while True:
            rows[entry.pid] = (entry.parent, entry.image.lower())
            if not next_(handle, ctypes.byref(entry)):
                if ctypes.get_last_error() != 18:  # ERROR_NO_MORE_FILES
                    raise ctypes.WinError(ctypes.get_last_error())
                return rows
    finally:
        kernel.CloseHandle(handle)


def windows_route(writer, roots):
    peer, local = writer.get_extra_info("peername"), writer.get_extra_info("sockname")
    owner = CHECK["windows_peer_owner"](peer, local)
    tree = windows_process_tree()
    if owner not in tree or CHECK["windows_peer_owner"](peer, local) != owner:
        return None
    pid, seen, sshd = owner, set(), False
    while pid in tree and pid not in seen:
        if pid in roots and roots[pid][1].poll() is None:
            return roots[pid][0]
        seen.add(pid)
        pid, image = tree[pid]
        sshd |= image.startswith("sshd")
    # Do not mistake a stock sshd orphan/unrelated server for the Local route.
    return None if sshd else "l"


def windows_proxy(ports, processes):
    roots = {proc.pid: (label, proc) for label, proc in processes.items()}

    def route(writer):
        return ports.get(windows_route(writer, roots))

    return loopback_proxy(route, host=HOST, port=8787)


@asynccontextmanager
async def loopback_proxy(route, **listener):
    active = set()

    async def pipe(reader, writer):
        while data := await reader.read(65536):
            writer.write(data)
            await writer.drain()

    async def proxy(reader, writer):
        remote = None
        try:
            port = route(writer)
            if port is None:
                return
            upstream, remote = await asyncio.open_connection(HOST, port)
            tasks = [asyncio.create_task(pipe(src, dst)) for src, dst in ((reader, remote), (upstream, writer))]
            try:
                await asyncio.wait(tasks, return_when=asyncio.FIRST_COMPLETED)
            finally:
                for task in tasks:
                    task.cancel()
                results = await asyncio.gather(*tasks, return_exceptions=True)
                for result in results:
                    if isinstance(result, Exception) and not isinstance(result, OSError):
                        raise result
        finally:
            writer.close()
            if remote is not None:
                remote.close()
                with suppress(OSError):
                    await remote.wait_closed()
            with suppress(OSError):
                await writer.wait_closed()

    # TaskGroup propagates ambiguous routing failures rather than silently dropping fixture evidence.
    async with asyncio.TaskGroup() as group:
        def accept(reader, writer):
            task = group.create_task(proxy(reader, writer))
            active.add(task)
            task.add_done_callback(active.discard)

        async with await asyncio.start_server(accept, **listener) as server:
            try:
                yield
            finally:
                server.close()
                for task in active:
                    task.cancel()


@asynccontextmanager
async def endpoints_for(root, servers, processes):
    async with AsyncExitStack() as stack:
        output = stack.enter_context((root / "events.log").open("x", encoding="ascii"))
        events, changed = [], asyncio.Event()

        def record(event, connection=None):
            events.append(event)
            print(event, file=output, flush=True)
            changed.set()

        async def observe(event, count=1):
            async with asyncio.timeout(DEADLINE):
                while events.count(event) < count:
                    changed.clear()
                    await changed.wait()

        endpoints = {label: Endpoint(label.upper(), record) for label in (*LABELS, "l")}
        if os.name == "nt":
            ports = {label: await stack.enter_async_context(endpoint.switching(0, gated=label == "b"))
                     for label, endpoint in endpoints.items()}
            await stack.enter_async_context(windows_proxy(ports, processes))

            async def control(command, label):
                if command == "stop":
                    record("COMMAND stop")
                    return
                await endpoints[label].control(command)
                record(f"COMMAND {command} {label}")
        else:
            children = {}

            @asynccontextmanager
            async def child(label, backend):
                proc = await asyncio.create_subprocess_exec(
                    *backend, f"switch-{label}", env=ENV, stdin=asyncio.subprocess.PIPE,
                    stdout=asyncio.subprocess.PIPE,
                )

                async def read_events():
                    while line := await proc.stdout.readline():
                        event = line.decode("ascii").strip()
                        record(f"{label.upper()} {event}" if event == "READY 8787" else event)

                reader = asyncio.create_task(read_events())
                try:
                    await observe(f"{label.upper()} READY 8787")
                    yield proc
                    proc.stdin.write(b"stop\n")
                    await proc.stdin.drain()
                    async with asyncio.timeout(DEADLINE):
                        assert await proc.wait() == 0
                        await reader
                finally:
                    if proc.returncode is None:
                        proc.kill()
                        await proc.wait()
                    await reader

            for label in LABELS:
                children[label] = await stack.enter_async_context(child(label, servers[label][-1]))

            async def control(command, label):
                event = f"COMMAND {command} {label}"
                count = events.count(event)
                children[label].stdin.write(f"{command}\n".encode("ascii"))
                await children[label].stdin.drain()
                await observe(event, count + 1)

        manifest = {label: {"host": HOST, "username": servers[label][0], "port": servers[label][1],
                            **endpoints[label].metadata()} for label in LABELS}
        if os.name == "nt":
            manifest.update(local=endpoints["l"].metadata(), backendPid=os.getpid())
        for label in LABELS:
            await observe(f"{label.upper()} CONSUMER READY")
        yield manifest, events, observe, control


async def installed(root, servers, processes):
    async with endpoints_for(root, servers, processes) as (manifest, _, _, control):
        commands = root / "commands.log"
        commands.touch(exist_ok=False)
        loop = asyncio.get_running_loop()
        eof = asyncio.Event()

        def watch_stdin():
            while os.read(sys.stdin.fileno(), 4096):
                pass
            with suppress(RuntimeError):  # A file stop may have already closed the event loop.
                loop.call_soon_threadsafe(eof.set)

        threading.Thread(target=watch_stdin, daemon=True).start()
        staging = root / "ready.tmp"
        staging.write_text(json.dumps(manifest), encoding="ascii")
        staging.rename(root / "ready.json")
        with commands.open(encoding="ascii") as queue:
            while not eof.is_set():
                at = queue.tell()
                command = queue.readline()
                if not command.endswith("\n"):
                    queue.seek(at)
                    try:
                        await asyncio.wait_for(eof.wait(), timeout=0.02)
                    except TimeoutError:
                        continue
                    break
                if command.strip() == "stop":
                    await control("stop", None)
                    break
                operation, label = command.split()
                await control(operation, label)


def destination(manifest, label):
    return {field: manifest[label][field] for field in ("host", "username", "port")}


def managed(manifest, label):
    return {"mode": "managed", "sshDestination": destination(manifest, label)}


def alias_managed(alias):
    return {"mode": "managed", "sshTarget": alias}


async def source(root, servers, processes, harness, offline):
    started = time.monotonic()
    async with endpoints_for(root, servers, processes) as (manifest, events, observe, control):
        config = root / "tunnel.json"
        proc = await asyncio.create_subprocess_exec(
            harness, "managed-switch", root, config, env=ENV,
            stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE,
        )

        async def ask(**request):
            proc.stdin.write(json.dumps(request).encode("ascii") + b"\n")
            await proc.stdin.drain()
            async with asyncio.timeout(DEADLINE):
                reply = await proc.stdout.readline()
            assert reply, "native Managed switch harness exited without a reply"
            return json.loads(reply)

        async def ready(expected="live"):
            async with asyncio.timeout(DEADLINE):
                while True:
                    status = await ask(ready=True)
                    if expected != "live":
                        assert not status["ready"], status
                    if status == {"diagnostic": expected, "ready": expected == "live"}:
                        return
                    await asyncio.sleep(0.02)

        def socket_for(path, port=FORWARD):
            return connect(f"ws://{HOST}:{port}/{path}", proxy=None, origin="http://tauri.localhost",
                           open_timeout=DEADLINE, close_timeout=1)

        async def receive(socket, kind):
            async with asyncio.timeout(DEADLINE):
                while (frame := json.loads(await socket.recv()))["type"] != kind:
                    pass
            return frame

        async def snapshot(socket, label, hp_delta=0):
            frame = await receive(socket, "snapshot")
            entry = manifest["local" if label == "l" else label]
            assert frame["context"] == entry["context"]
            assert frame["state"]["character"]["name"] == entry["name"]
            assert frame["state"]["character"]["hp"]["current"] == entry["hp"] + hp_delta

        async def submit(label, command, expected):
            async with socket_for("action") as action:
                await action.send(encode_action(StateContext(**manifest[label]["context"]), command))
                assert (await receive(action, "action-result"))["status"] == expected

        def dispatched():
            return [(line[0], json.loads(line.split(" ACTION ", 1)[1])["command"])
                    for line in events if " ACTION " in line]

        async def activate(update):
            start = time.monotonic()
            reply = await ask(update=update, connect=True)
            native = time.monotonic()
            assert reply["outcome"] == "activated", reply
            for key in ("running", "saved"):
                settings = reply["settings"][key]
                assert all(settings[field] == value for field, value in update.items()), reply
                if update["mode"] == "managed":
                    assert settings["sshTarget"] == update.get("sshTarget", ""), reply
                    assert settings.get("sshDestination") == update.get("sshDestination"), reply
            return start, native

        async def retire(socket, label):
            async with asyncio.timeout(DEADLINE):
                await socket.wait_closed()
            await observe(f"{label.upper()} CLOSED /state", events.count(f"{label.upper()} OPEN /state"))

        expected_actions = []

        async def play(label, command, *, wrong=None):
            if wrong:
                await submit(wrong, "say wrong-context", "rejected")
            consumer = f"{label.upper()} CONSUMER READY"
            next_registration = events.count(consumer) + 1
            await submit(label, command, "forwarded")
            await observe(consumer, next_registration)
            expected_actions.append((label.upper(), command))
            assert dispatched() == expected_actions

        foreign = None
        try:
            async with AsyncExitStack() as sockets:
                async def routed_state(case, timing, label, *, hp_delta=0, release=False, boot=None):
                    start, native = timing
                    if boot is None:
                        boot = await ask(boot=True)
                    assert boot["managedGameplay"] and boot["stateUrl"] == f"ws://{HOST}:{FORWARD}/state"
                    await ready()
                    ssh = time.monotonic()
                    opened = f"{label.upper()} OPEN /state"
                    count = events.count(opened) + 1
                    state = await sockets.enter_async_context(socket_for("state"))
                    await observe(opened, count)
                    if release:
                        await control("release", label)
                    await snapshot(state, label, hp_delta)
                    fresh = time.monotonic()
                    print(f"Managed {case}: native_save_reply={native - start:.3f}s; "
                          f"ssh_ready_after_reply={ssh - native:.3f}s; "
                          f"fresh_state_after_ssh_ready={fresh - ssh:.3f}s; "
                          f"controlled_save_to_fresh_state={fresh - start:.3f}s", flush=True)
                    return state, boot["generation"]

                node = None
                if os.name == "nt":
                    node = await sockets.enter_async_context(socket_for("state", 8787))
                    await snapshot(node, "l")

                first = await ask(boot=True)
                assert first["mode"] == "unconfigured", first
                a, generation = await routed_state(
                    "first setup to structured A", await activate(managed(manifest, "a")), "a",
                )
                await play("a", "say fixture-a")
                assert (await ask(update=managed(manifest, "a"), connect=True))["outcome"] == "unchanged"
                saved = await ask(update=managed(manifest, "b"), connect=False)
                assert saved["settings"]["running"]["sshDestination"] == destination(manifest, "a")
                assert saved["settings"]["saved"]["sshDestination"] == destination(manifest, "b")
                assert "A CLOSED /state" not in events and "B OPEN /state" not in events
                await control("update", "a")
                await snapshot(a, "a", hp_delta=1)

                timing = await activate(managed(manifest, "b"))
                assert not (await ask(ready=True, generation=generation))["ready"]
                stale = await ask(update={"mode": "local"}, connect=True, generation=generation)
                assert stale["outcome"] == "stale", stale
                await retire(a, "a")
                b, _ = await routed_state("structured A to structured B (gated state)", timing, "b", release=True)
                assert events.index("A CLOSED /state") < events.index("B OPEN /state")
                await play("b", "say fixture-b", wrong="a")

                timing = await activate(alias_managed(ALIAS_A))
                await retire(b, "b")
                a, _ = await routed_state("structured B to alias A", timing, "a", hp_delta=1)
                await play("a", "say fixture-alias-a", wrong="b")

                timing = await activate(managed(manifest, "b"))
                await retire(a, "a")
                b, _ = await routed_state("alias A to structured B", timing, "b")
                await play("b", "say fixture-structured-b", wrong="a")

                rejected = alias_managed(REJECTED_ALIAS)
                timing = await activate(rejected)
                await retire(b, "b")
                assert (await ask(boot=True))["managedGameplay"]
                await ready("ssh_unavailable")
                unavailable = time.monotonic()
                assert not CHECK["listening"](FORWARD), "failed Managed replacement left a usable forward"
                assert (await ask(settings=True))["running"]["sshTarget"] == REJECTED_ALIAS
                assert dispatched() == expected_actions
                print(f"Managed structured B to rejected alias: native_save_reply={timing[1] - timing[0]:.3f}s; "
                      f"ssh_unavailable_after_reply={unavailable - timing[1]:.3f}s", flush=True)

                # The backing producer can publish even when no Managed forward is serving.
                await control("update", "a")
                if node is not None:
                    await control("update", "l")
                    await snapshot(node, "l", hp_delta=1)
                    assert "L CLOSED /state" not in events
                assert not CHECK["listening"](FORWARD), "failed route fell back before recovery"

                timing = await activate(managed(manifest, "a"))
                a, _ = await routed_state("rejected alias to structured A", timing, "a", hp_delta=2)
                await play("a", "say fixture-recovered-a", wrong="b")
                if node is not None:
                    await control("update", "l")
                    await snapshot(node, "l", hp_delta=2)
                    assert "L CLOSED /state" not in events

                opened = [event for event in events if event.endswith(" OPEN /state")]
                timing = await activate(alias_managed(OFFLINE_ALIAS))
                await retire(a, "a")
                boot = await ask(boot=True)
                await ready("ssh_unavailable")
                offline_settings = await ask(settings=True)
                offline_config = config.read_bytes()
                assert not CHECK["listening"](FORWARD), "unreachable SSH alias left a usable forward"
                assert [event for event in events if event.endswith(" OPEN /state")] == opened
                assert dispatched() == expected_actions

                # Bring the same address up without refreshing the generation or saving again.
                await sockets.enter_async_context(loopback_proxy(lambda _: servers["b"][1], sock=offline))
                b, _ = await routed_state("offline alias to live on the same selection", timing, "b", boot=boot)
                assert (await ask(settings=True)) == offline_settings
                assert config.read_bytes() == offline_config
                await play("b", "say fixture-offline-recovered-b", wrong="a")

                await activate({"mode": "external"})
                await retire(b, "b")
                assert dispatched() == expected_actions
            assert not CHECK["listening"](FORWARD), "the owned Managed forward survived activation"
            await ask(boot=True)
            target = manifest["b"]
            foreign = subprocess.Popen(
                [CHECK["openssh"]("ssh"), "-F", root / "ssh.config", "-S", "none", "-N", "-T",
                 "-o", "BatchMode=yes", "-o", "ExitOnForwardFailure=yes", "-L", f"{HOST}:{FORWARD}:{HOST}:8787",
                 "-p", str(target["port"]), "-l", target["username"], HOST],
                env=ENV, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
            )
            await asyncio.to_thread(CHECK["wait_until"], lambda: CHECK["listening"](FORWARD, foreign.pid),
                                    "independent external forward", foreign)
            async with socket_for("state") as external:
                await snapshot(external, "b")
                old_config = config.read_bytes()
                refused = await ask(update=managed(manifest, "a"), connect=True)
                assert refused == {"outcome": "refused", "error": "managed_port_occupied"}, refused
                assert config.read_bytes() == old_config, "occupied Managed save changed persisted settings"
                await play("b", "say fixture-external", wrong="a")
        finally:
            proc.stdin.close()
            try:
                async with asyncio.timeout(DEADLINE):
                    assert await proc.wait() == 0
                    assert dispatched() == expected_actions
                    if foreign is not None:
                        assert CHECK["listening"](FORWARD, foreign.pid), "native shutdown disturbed the external listener"
            finally:
                if proc.returncode is None:
                    proc.kill()
                    await proc.wait()
                if foreign is not None:
                    CHECK["stop"](foreign)
    print(f"{sys.platform} Managed switch fixture: PASS ({time.monotonic() - started:.3f}s)", flush=True)


def main():
    if not __debug__:
        raise RuntimeError("run the SSH acceptance with Python assertions enabled")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("container", "windows", "installed"))
    parser.add_argument("path", type=Path, help="native harness or empty installed fixture directory")
    args = parser.parse_args()
    windows = args.mode != "container"
    if (windows and os.name != "nt") or (not windows and sys.platform != "linux"):
        parser.error("windows and installed require native Windows; container requires Linux")
    if windows and os.environ.get("IMP_ACCEPTANCE_RUNNER") != "github-hosted":
        parser.error("run Windows OpenSSH fixtures only on a disposable GitHub-hosted runner")
    assert not CHECK["listening"](FORWARD), "Managed switch fixture requires free 8789"
    if windows:
        assert not CHECK["listening"](8787), "Windows OpenSSH fixture requires free 8787"
    with ExitStack() as stack:
        if args.mode == "installed":
            root = args.path.resolve()
            root.mkdir(exist_ok=True)
            assert not any(root.iterdir()), "installed fixture directory must be empty"
        else:
            harness = args.path.resolve(strict=True)
            root = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix="imp-managed-switch-")))
        try:
            with servers_for(root) as (servers, processes, startups):
                if args.mode == "installed":
                    ssh_config = write_ssh_config(root, servers)
                    profile = CHECK["install_alias"](
                        root, None, None, startups["a"], config_bytes=ssh_config.read_bytes(),
                    )
                    with profile:
                        asyncio.run(installed(root, servers, processes))
                else:
                    with socket.socket() as offline:
                        if windows:
                            offline.setsockopt(socket.SOL_SOCKET, socket.SO_EXCLUSIVEADDRUSE, 1)
                        offline.bind((HOST, 0))
                        write_ssh_config(root, servers, offline_port=offline.getsockname()[1])
                        asyncio.run(source(root, servers, processes, harness, offline))
        except BaseException:
            if windows:
                for label in LABELS:
                    print(f"Windows switch fixture {label}: {CHECK['read_startup_evidence'](root / label)}", file=sys.stderr)
            raise


if __name__ == "__main__":
    main()
