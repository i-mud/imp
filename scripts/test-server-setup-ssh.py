#!/usr/bin/env python3
"""Exercise native Managed server setup over disposable OpenSSH connections."""

import argparse
import json
import os
import queue
import runpy
import secrets
import socket
import subprocess
import tempfile
import threading
from contextlib import contextmanager
from pathlib import Path


SCRIPTS = Path(__file__).resolve().parent
CHECK = runpy.run_path(str(SCRIPTS / "test-managed-check.py"))
HOST = CHECK["HOST"]
PORT = CHECK["CONTAINER_PORT"]
FIXTURE = "/run/imp-setup"
ORIGINAL = "; fixture TinyFugue startup"

SESSION = r'''#!/bin/sh
set -eu
[ "$SSH_ORIGINAL_COMMAND" = '/bin/sh -s' ] || exit 99
printf 'session\n' >> /run/imp-setup/commands
export HOME=$(cat /run/imp-setup/home)
export PATH=/run/imp-setup/bin:$PATH
. /run/imp-setup/gate
fixture_gate before_admission
exec /bin/sh -s
'''

# Only the selected production call blocks. A separate SSH probe may run while it is blocked.
GATE = r'''
fixture_gate() {
    [ -f "$HOME/gate" ] && [ "$(cat "$HOME/gate")" = "$1" ] || return 0
    mkdir "$HOME/gate-entered" 2>/dev/null || return 0
    printf '%s\n' "$1" > "$HOME/entered"
    read -r signal < "$HOME/release"
    if [ "$signal" = abort ]; then
        case $1 in before_launch | post_verify) [ "$PPID" -gt 1 ] && kill -KILL "$PPID" ;; esac
        exit 1
    fi
}
fixture_phase() {
    for phase in "$HOME"/.imp-provision/attempts/*/phase; do
        if [ -f "$phase" ] && [ "$(cat "$phase")" = "$1" ]; then
            fixture_gate "$1"
            return
        fi
    done
}
'''

WRAPPER = r'''#!/bin/sh
set -eu
. /run/imp-setup/gate
name=${0##*/}
case $name in
    setsid) fixture_gate before_launch ;;
    cp) fixture_phase download ;;
    timeout) fixture_phase install; fixture_phase post_verify ;;
esac
exec "/usr/bin/$name" "$@"
'''

SYSTEMCTL = r'''#!/bin/sh
set -eu
[ "$1" = --user ]; shift
operation=$1; shift
units=$HOME/.config/systemd/user
state=$HOME/.fixture-units
case $operation in
    show-environment | daemon-reload | reset-failed) ;;
    show)
        case $1 in
            --property=UnitPath) echo "$units.control $units /etc/systemd/user" ;;
            *)
                loaded=not-found active=inactive enabled= fragment=
                if [ -f "$units/$1" ]; then loaded=loaded fragment=$units/$1; fi
                [ ! -f "$state/$1.enabled" ] || enabled=enabled
                [ ! -f "$state/$1.active" ] || active=active
                case $2 in
                    --property=ActiveState) printf '%s\n' "$active" ;;
                    --property=LoadState,ActiveState,UnitFileState,FragmentPath,DropInPaths)
                        if [ "$loaded" = loaded ]; then enabled=${enabled:-disabled}; fi
                        printf 'LoadState=%s\nActiveState=%s\nUnitFileState=%s\nFragmentPath=%s\nDropInPaths=\n' \
                            "$loaded" "$active" "$enabled" "$fragment" ;;
                    *) printf 'LoadState=%s\nActiveState=%s\nUnitFileState=%s\n' "$loaded" "$active" "$enabled" ;;
                esac
                ;;
        esac
        ;;
    enable | restart)
        mkdir -p "$state"
        case $operation in enable) field=enabled ;; restart) field=active ;; esac
        for unit; do
            [ -f "$units/$unit" ]
            touch "$state/$unit.$field"
        done
        ;;
    is-active) [ -f "$state/${2:-$1}.active" ] ;;
    is-enabled) [ -f "$state/${2:-$1}.enabled" ] ;;
    *) exit 99 ;;
esac
'''


@contextmanager
def setup(harness, root, username, port, label, *, startup=None, trust="trusted", alias=False,
          config_port=None):
    # The helper chooses the wrong fixture identity by this label only.
    config, known_hosts = CHECK["ssh_config"](
        label, root, username, port, config_port or port, trust=trust, alias=alias,
    )
    config.write_text(
        config.read_text(encoding="utf-8").replace("StrictHostKeyChecking yes", "StrictHostKeyChecking no")
        + " NoHostAuthenticationForLocalhost yes\n RemoteCommand false\n RequestTTY force\n"
        + " StdinNull yes\n SessionType none\n LocalForward 127.0.0.1:8789 127.0.0.1:8787\n",
        encoding="utf-8",
    )
    original = config.read_bytes(), known_hosts.read_bytes()
    destination = {"sshTarget": CHECK["ALIAS"]} if alias else {
        "sshDestination": {"host": HOST, "username": username, "port": port},
    }
    args = [harness, "server-setup", "probe" if startup is None else "install",
            CHECK["openssh"]("ssh"), config, json.dumps(destination)]
    if startup is not None:
        args.append(startup)
    with tempfile.TemporaryFile() as error, subprocess.Popen(
        args, cwd=root, env=CHECK["ENV"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
        stderr=error, text=True, encoding="utf-8",
    ) as process:
        events = queue.Queue()

        def read_events():
            try:
                for line in process.stdout:
                    events.put(line.rstrip("\n"))
            finally:
                events.put("")

        def expect(prefix):
            try:
                line = events.get(timeout=40)
            except queue.Empty:
                raise AssertionError(f"{label}: native setup did not send {prefix!r}") from None
            if prefix == "pid " and line.startswith("result "):
                result = json.loads(line.removeprefix("result "))["result"]
                raise AssertionError(f"{label}: setup returned {result} before spawning SSH")
            assert line.startswith(prefix), f"{label}: expected native setup {prefix!r}"
            return line[len(prefix):]

        def control(command):
            process.stdin.write(command + "\n")
            process.stdin.flush()

        def outcome():
            result = json.loads(expect("result "))
            control("shutdown")
            assert process.wait(timeout=10) == 0, f"{label}: native retirement failed"
            assert (config.read_bytes(), known_hosts.read_bytes()) == original, f"{label}: changed SSH files"
            return result

        reader = threading.Thread(target=read_events)
        reader.start()
        try:
            yield int(expect("pid ")), control, outcome
        finally:
            CHECK["stop"](process)
            reader.join()


def try_setup(*args, expected, reason=None, **options):
    with setup(*args, **options) as (_, _, outcome):
        result = outcome()
    assert result["result"] == expected, result
    if reason is not None:
        assert result["reason"] == reason, result
    return result


def transport_failures(harness, root, login, port, audit):
    for case, trust, reason in (("unknown", "unknown", "host_verification"),
                                ("changed", "changed", "host_verification"),
                                ("unauthorized", "trusted", "authentication")):
        try_setup(harness, root, login, port, case, trust=trust, expected="failed", reason=reason)
        assert not audit(), f"{case}: sshd accepted a command session"
        print(f"OpenSSH setup: {case} rejected before command execution", flush=True)


@contextmanager
def linux_server(root, archive):
    support = runpy.run_path(str(SCRIPTS / "run-guided-forward-fixture.py"))
    docker = support["docker"]
    image = support["build_image"](SCRIPTS.parent / "services" / "relay")
    name = "imp-server-setup-" + secrets.token_hex(8)
    docker("run", "--rm", "--init", "--detach", "--name", name,
           "--publish", f"{HOST}::{PORT}", image, "sleep", "600")
    try:
        def remote(*args, **kwargs):
            return docker("exec", "-i", name, *args, **kwargs)

        remote("mkdir", "-p", f"{FIXTURE}/bin", "/home/imp-cases")
        remote("install", "-o", "impfixture", "-m", "600", "/dev/null", f"{FIXTURE}/commands")
        for path, body in (("session", SESSION), ("gate", GATE), ("bin/systemctl", SYSTEMCTL),
                           ("bin/setsid", WRAPPER), ("bin/cp", WRAPPER), ("bin/timeout", WRAPPER),
                           ("sshd.conf", support["SERVER"].replace("MaxSessions 0", "MaxSessions 1")
                            + f"ForceCommand {FIXTURE}/session\n"),
                           ("authorized", CHECK["authorize"](root, True, None))):
            target = f"{FIXTURE}/{path}" if path != "authorized" else "/run/imp-authorized"
            remote("sh", "-ec", 'cat > "$1"; chmod 755 "$1"', "imp-fixture", target, data=body.encode())
        remote("ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", "/run/imp-host")
        (root / "host_key.pub").write_text(remote("cat", "/run/imp-host.pub") + "\n", encoding="ascii")
        for file in (archive, archive.with_name(archive.name + ".sha256")):
            docker("cp", str(file), f"{name}:{FIXTURE}/")
        remote("/usr/sbin/sshd", "-f", f"{FIXTURE}/sshd.conf")
        docker("cp", str(CHECK["ENDPOINT"]), f"{name}:{FIXTURE}/endpoint.py")
        backend = ["docker", "exec", "-i", name, "python", "-u", f"{FIXTURE}/endpoint.py"]
        yield remote, support["published_port"](name, PORT), backend
    finally:
        docker("rm", "-f", name)


def select_home(remote, label, archive, *, gate=None):
    home = f"/home/imp-cases/{label}"
    remote("sh", "-ec", r'''
        home=$1 archive=$2 gate=$3 original=$4
        install -d -m 700 -o impfixture "$home" "$home/.imp-provision" "$home/.imp-provision/incoming"
        install -m 600 -o impfixture /run/imp-setup/"$archive" /run/imp-setup/"$archive.sha256" "$home/.imp-provision/incoming/"
        printf '%s\n' "$original" > "$home/startup.tf"
        if [ -n "$gate" ]; then
            printf '%s\n' "$gate" > "$home/gate"
            mkfifo -m 600 "$home/entered" "$home/release"
        fi
        chown impfixture "$home"/*
        printf '%s\n' "$home" > /run/imp-setup/home
    ''', "imp-fixture", home, archive.name, gate or "", ORIGINAL)
    return home


def installed(attempt):
    for key, value in {
        "state": "installed", "reportQuality": "ok", "transaction": "completed",
        "mutation": "started", "rollback": "not_needed", "capture": "inserted",
        "historicalVerification": "yes", "services": "active", "health": "ok",
        "historyBinding": "matches_candidate", "manuallyResolved": False,
    }.items():
        assert attempt[key] == value, attempt


def incomplete(attempt, phase):
    assert attempt["id"] and attempt["state"] == "unresolved", attempt
    assert attempt["phase"] == phase, attempt
    assert attempt["manuallyResolved"] is False, attempt
    assert attempt["currentVerification"] == "not_verified", attempt
    for key in ("reportQuality", "transaction", "mutation", "rollback", "capture",
                "historicalVerification", "services", "health"):
        assert attempt[key] == "unknown", attempt


def linux(harness, root, archive):
    assert not CHECK["listening"](8789), "setup acceptance requires free 8789"
    for key in ("client_key", "wrong_key"):
        CHECK["keygen"](root / key)
    login = "impfixture"
    with linux_server(root, archive) as (remote, port, backend), CHECK["independent"](
        root, login, port, backend,
    ) as alive:
        home = select_home(remote, "fresh", archive)
        transport_failures(harness, root, login, port, lambda: remote("cat", f"{FIXTURE}/commands"))
        with CHECK["reserve_port"]() as unused:
            try_setup(harness, root, login, unused, "unreachable", expected="failed", reason="connection_failed")
            probe = try_setup(harness, root, login, port, "structured", config_port=unused, expected="server")
        assert probe["report"]["verdict"] == "eligible", probe
        assert probe["report"]["installation"]["state"] == "absent", probe
        remote("test", "!", "-e", f"{home}/.local/state/imp-install.lock")
        assert remote("cat", f"{FIXTURE}/commands") == "session"
        remote("usermod", "-s", "/usr/sbin/nologin", login)
        try:
            try_setup(harness, root, login, port, "nologin", expected="command_unavailable")
            assert remote("cat", f"{FIXTURE}/commands") == "session"
        finally:
            remote("usermod", "-s", "/bin/sh", login)
        alive()
        with CHECK["endpoint"](backend, "live", root / "setup-relay.audit"):
            success = try_setup(harness, root, login, port, "alias", alias=True,
                                startup=f"{home}/startup.tf", expected="attempt")
            installed(success["attempt"])
            remote("sh", "-ec", r'''
                { printf '%s\n' '/load ~/.config/imp/capture.tf' "$2"; } | cmp - "$1/startup.tf"
                printf '%s\n' "$2" | cmp - "$1"/startup.tf.imp-backup.*
            ''', "imp-fixture", home, ORIGINAL)

            def mtimes():
                return remote("find", home, "-type", "f", "-printf", "%p %T@\n")

            before = mtimes()
            existing = try_setup(harness, root, login, port, "existing-probe", expected="server")
            assert existing["report"]["verdict"] == "existing_installation", existing
            assert existing["report"]["installation"]["version"] == existing["report"]["expectedVersion"], existing
            refused = try_setup(harness, root, login, port, "existing-install",
                                startup=f"{home}/startup.tf", expected="refused")
            assert refused["report"]["verdict"] == "existing_installation", refused
            assert mtimes() == before, "refusing an existing install changed its files"
            print("OpenSSH setup: fresh exact candidate archive installed; existing install untouched", flush=True)
            cancelled(harness, root, archive, login, port, remote, alive)
        alive()
        assert not CHECK["listening"](8789), "server setup opened a gameplay listener"


def cancelled(harness, root, archive, login, port, remote, alive):
    with socket.socket() as stalled:
        stalled.bind((HOST, 0))
        stalled.listen()
        stalled.settimeout(10)
        with setup(harness, root, login, stalled.getsockname()[1], "cancel-auth") as (pid, control, outcome):
            with stalled.accept()[0], CHECK["retained_client"](pid) as exited:
                control("cancel")
                assert outcome()["result"] == "stopped"
                assert exited(), "SSH client survived a stopped handshake"
    alive()
    print("OpenSSH setup: stopped during SSH authentication handshake", flush=True)
    for case, phase, signal in (
        ("before_admission", "before_admission", "abort"),
        ("before_launch", "before_launch", "abort"),
        ("download", "download", "release"),
        ("install", "install", "release"),
        ("post_verify", "post_verify", "release"),
        ("interrupted_post_verify", "post_verify", "abort"),
    ):
        home = select_home(remote, f"cancel-{case}", archive, gate=phase)
        with setup(harness, root, login, port, f"cancel-{case}", startup=f"{home}/startup.tf") as (
            pid, control, outcome,
        ):
            with CHECK["retained_client"](pid) as exited:
                assert remote("timeout", "15", "cat", f"{home}/entered") == phase
                assert not CHECK["listening"](8789), f"setup started a configured forward at {phase}"
                control("cancel")
                assert outcome()["result"] == "stopped"
                assert exited(), f"SSH client survived stop at {phase}"
        alive()
        if phase != "before_admission":
            held = try_setup(harness, root, login, port, f"held-{case}", expected="server")["report"]
            assert held["verdict"] == "install_in_progress" and held["lock"] == "held", held
            incomplete(held["lastAttempt"], None if phase == "before_launch" else phase)
            attempt_id = held["lastAttempt"]["id"]
        remote("timeout", "10", "sh", "-ec", 'printf "%s\n" "$2" > "$1/release"',
               "imp-fixture", home, signal)
        if phase != "before_admission":
            # The lock was positively observed held. Its next acquisition is a completion barrier.
            remote("flock", "-w", "40", f"{home}/.local/state/imp-install.lock", "/bin/true", timeout=45)
        report = try_setup(harness, root, login, port, f"reconcile-{case}", expected="server")["report"]
        attempt = report["lastAttempt"]
        installation = report["installation"]
        if phase == "before_admission":
            assert report["verdict"] == "eligible" and report["lock"] == "absent", report
            assert attempt is None and installation["state"] == "absent", report
            continue
        assert report["lock"] == "free" and attempt["id"] == attempt_id, report
        if signal == "abort":
            assert report["verdict"] == "needs_recovery", report
            incomplete(attempt, None if phase == "before_launch" else phase)
            if phase == "post_verify":
                # The installer report and active installation alone do not prove a completed attempt.
                remote("test", "-f", f"{home}/.imp-provision/attempts/{attempt_id}/report")
                assert installation["state"] == "present", report
            else:
                assert installation["state"] == "absent", report
            refused = try_setup(harness, root, login, port, f"retry-{case}",
                                startup=f"{home}/startup.tf", expected="refused")["report"]
            assert refused["verdict"] == "needs_recovery", refused
            rejected_attempt = refused["lastAttempt"]
            assert rejected_attempt["id"] == attempt_id and rejected_attempt["state"] == "unresolved", refused
        else:
            assert report["verdict"] == "existing_installation", report
            installed(attempt)
            assert attempt["currentVerification"] == "not_verified", attempt
            assert attempt["discrepancy"] == "none", attempt
            assert installation["state"] == "present", report
            assert installation["direct"] == "no", report
            assert installation["version"] == report["expectedVersion"], report
            assert installation["relay"] == installation["feed"] == "active", report
            assert installation["health"] == "ok", report
            if phase == "post_verify":
                remote("rm", f"{home}/.fixture-units/imp-feed.service.active")
                drift = try_setup(harness, root, login, port, "reconcile-inactive-feed",
                                  expected="server")["report"]
                assert drift["installation"]["feed"] == "inactive", drift
                assert drift["lastAttempt"] == attempt, drift
        print(f"OpenSSH setup: stopped at {case} and reconciled native evidence", flush=True)


def windows(harness, root):
    assert not CHECK["listening"](8787) and not CHECK["listening"](8789), "hosted setup fixture requires free ports"
    with CHECK["report_windows_startup"]() as diagnostics, CHECK["windows_server"](
        root, diagnostics, command_sessions=True,
    ) as (login, port, _, _, backend), CHECK["independent"](
        root, login, port, backend, diagnostics,
    ) as alive:
        diagnostics.ready()
        transport_failures(harness, root, login, port, diagnostics.command_audit)
        try_setup(harness, root, login, port, "no-posix-shell", expected="command_unavailable")
        assert diagnostics.command_audit(), "verified Windows login did not reach command execution"
        alive()
        assert not CHECK["listening"](8789), "server setup opened a gameplay listener"
        print("Windows OpenSSH setup: authenticated server without a POSIX shell cannot run the setup command", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("container", "windows"))
    parser.add_argument("harness", type=Path)
    parser.add_argument("archive", type=Path, nargs="?")
    args = parser.parse_args()
    if not __debug__:
        parser.error("run SSH acceptance with assertions enabled")
    harness = args.harness.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="imp-server-setup-") as directory:
        root = Path(directory)
        if args.mode == "windows":
            if args.archive or os.name != "nt" or os.environ.get("IMP_ACCEPTANCE_RUNNER") != "github-hosted":
                parser.error("windows mode requires an isolated GitHub-hosted Windows runner and no archive argument")
            windows(harness, root)
        else:
            if not args.archive or os.name != "posix":
                parser.error("container mode requires a Linux client and its compiled-in candidate archive")
            linux(harness, root, args.archive.resolve(strict=True))


if __name__ == "__main__":
    main()
