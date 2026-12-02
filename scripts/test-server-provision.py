#!/usr/bin/env python3
"""Run the rendered POSIX provisioning script against a built Linux server archive."""

import argparse
import base64
import contextlib
import fcntl
import hashlib
import json
import os
import re
import runpy
import select
import shutil
import signal
import socket
import stat
import subprocess
import tarfile
import tempfile
from pathlib import Path
from unittest.mock import patch


ROOT = Path(__file__).resolve().parents[1]
DEPLOY = ROOT / "deploy"
STARTUP = b"/world x\n"
HOOK = b"/load ~/.config/imp/capture.tf\n"
GUARD = 45  # Failure bound only: tests synchronize through the socket or process exit.
ATTEMPT_ID = "20000101T000000Z-00000001"
PRIVILEGE = ("sudo", "su", "doas", "pkexec", "run0")

# Only system boundaries are replaced. Acquisition copies the original archive
# bytes, and tar, timeout, flock and the extracted installer/runtime really run.
SHIMS = r'''
name=${0##*/}
post() {
  for phase in "$HOME"/.imp-provision/attempts/*/phase; do
    if [ -f "$phase" ] && [ "$(cat "$phase")" = post_verify ]; then return 0; fi
  done
  return 1
}
case $name in
  sudo|su|doas|pkexec|run0) printf '%s\n' "$name $*" >> "$SITE/privilege"; exit 97 ;;
  loginctl) printf 'no\n'; exit 0 ;;
  uname) if [ "${BAD_ARCH-}" = yes ] && [ "$*" = -m ]; then echo aarch64; exit 0; fi ;;
  id) if [ "${ROOT_ACCOUNT-}" = yes ] && [ "$*" = -u ]; then echo 0; exit 0; fi ;;
  stat)
    if [ "${ROOT_ACCOUNT-}" = yes ] && [ "${1-}:${2-}" = '-c:%u %a' ]; then
      owner_mode=$("$REAL/$name" "$@") || exit $?
      printf '0 %s\n' "${owner_mode#* }"; exit 0
    fi ;;
  getconf)
    if [ "$*" = GNU_LIBC_VERSION ]; then
      if [ "${OLD_GLIBC-}" = yes ]; then echo 'glibc 2.35'; exit 0; fi
      if [ -n "${FACT_RACE-}" ] && ! mkdir "$SITE/fact-sample" 2>/dev/null; then
        case $FACT_RACE in
          appears) mkdir -p "$HOME/.local/state/imp" ;;
          disappears) rmdir "$HOME/.local/state/imp" ;;
          platform) echo 'glibc 2.35'; exit 0 ;;
        esac
      fi
    fi ;;
  setsid) if [ "${FAIL-}" = ambiguous_launch ]; then exit 96; fi ;;
  timeout)
    case "$*" in *./install.sh*)
      if [ "${BLOCK-}" = install ]; then event; fi
      if [ "${FAIL-}" = installer_busy ]; then exec 8>&-; fi ;;
    esac ;;
  tar)
    printf '%s\n' "$*" >> "$SITE/extraction"
    if [ "${BLOCK-}" = extract ]; then event; fi
    if [ "${FAIL-}" = extract ]; then exit 96; fi ;;
  sleep)
    if post; then exit 0; fi
    echo 'Unexpected wait outside health convergence' >&2; exit 96 ;;
  systemctl)
    case "$*" in
      '--user show-environment')
        if [ "${NO_MANAGER-}" = yes ] ||
           { [ "${FACT_RACE-}" = manager ] && ! mkdir "$SITE/manager-sample" 2>/dev/null; }; then exit 1; fi
        if [ "${FACT_RACE-}" = refusal ] && ! mkdir "$SITE/manager-first" 2>/dev/null &&
           ! mkdir "$SITE/manager-second" 2>/dev/null; then exit 1; fi ;;
      '--user show imp-gateway.service --property=LoadState,ActiveState,UnitFileState')
        if [ "${FACT_RACE-}" = direct ] && ! mkdir "$SITE/gateway-first" 2>/dev/null &&
           ! mkdir "$SITE/gateway-second" 2>/dev/null; then
          printf 'LoadState=loaded\nActiveState=active\nUnitFileState=enabled\n'; exit 0
        fi ;;
      '--user show imp-gateway.service --property=LoadState,ActiveState,UnitFileState,FragmentPath,DropInPaths --all')
        gateway="$HOME/.config/systemd/user/imp-gateway.service"
        active=inactive enabled=disabled dropins=
        if [ -e "$IMP_TEST_UNITS/active-imp-gateway.service" ]; then active=active; fi
        if [ -e "$IMP_TEST_UNITS/enabled-imp-gateway.service" ]; then enabled=enabled; fi
        if [ -f "$gateway.d/override.conf" ]; then dropins=$gateway.d/override.conf; fi
        printf 'LoadState=loaded\nActiveState=%s\nUnitFileState=%s\nFragmentPath=%s\nDropInPaths=%s\n' \
          "$active" "$enabled" "$gateway" "$dropins"
        exit 0 ;;
      '--user restart imp-relay.service')
        if [ "${BLOCK-}" = timeout ]; then exec event term; fi
        if [ "${BLOCK-}" = manual ]; then event; fi ;;
      '--user show '*' --property=ActiveState --value'|'--user show --property=ActiveState --value '*)
        for unit; do case "$unit" in imp-*.service) break ;; esac; done
        printf 'show %s ActiveState\n' "$unit" >> "$IMP_TEST_UNITS/calls.log"
        if [ -e "$IMP_TEST_UNITS/active-$unit" ]; then echo active; else echo inactive; fi
        exit 0 ;;
    esac ;;
  curl)
    dest= url= is_health=no
    while [ "$#" -gt 0 ]; do
      case $1 in
        --output|-o) dest=$2; shift ;;
        --output=*) dest=${1#*=} ;;
        http://127.0.0.1:8787/healthz) is_health=yes ;;
        https://*) url=$1 ;;
      esac
      shift
    done
    if [ "$is_health" = yes ]; then
      if post; then
        printf '.\n' >> "$SITE/health"
        if [ "${HEALTH-}" = failed ] ||
           { [ "${HEALTH-}" = converges ] && [ "$(wc -l < "$SITE/health")" -ne 3 ]; }; then
          printf 503; exit 0
        fi
      elif [ "${HEALTH-}" = converges ]; then
        printf 503; exit 0
      fi
      printf 200; exit 0
    fi
    [ -n "$dest" ] && [ -n "$url" ] || exit 96
    printf '%s\n' "$url" >> "$SITE/acquisition"
    case $url in
      */"${ARCHIVE##*/}")
        if [ "${BLOCK-}" = download ]; then event; fi
        if [ "${FAIL-}" = download ]; then exit 96; fi
        cp -- "$ARCHIVE" "$dest" ;;
      */"${ARCHIVE##*/}".sha256)
        if [ "${FAIL-}" = sidecar ]; then printf 'not the bound sidecar\n' > "$dest";
        else cp -- "$ARCHIVE.sha256" "$dest"; fi ;;
      *) exit 96 ;;
    esac
    exit $? ;;
  sync)
    last=; for last; do :; done
    case ${FAIL-}:$last in
      launch:*/attempts/*) if [ "$#" -eq 5 ]; then exit 96; fi ;;
      report_file:*/report.*) exit 96 ;;
      report_unconfirmed:*/attempts/*|report_visible:*/attempts/*)
        if [ -f "$last/report" ] && [ ! -e "$SITE/report-visible" ]; then
          : > "$SITE/report-visible"; exit 96
        fi
        if [ "${FAIL-}" = report_unconfirmed ] && [ "${2-}" = "$last/report" ]; then exit 96; fi ;;
      rollback_sync:*) if [ "${1-}" = -f ]; then exit 96; fi ;;
      prior-outcome-sync:*/attempts/*) if [ "${2-}" = "$last/outcome" ]; then exit 96; fi ;;
      outcome_dir_sync:*/attempts/*)
        if [ -f "$last/outcome" ]; then exit 96; fi ;;
    esac ;;
  ln)
    for dest; do :; done
    case ${FAIL-}:$dest in
      report_dir:*/report|outcome_dir:*/outcome) mkdir -- "$dest" || exit 96 ;;
    esac
    if [ "${FAIL-}" = report_invalid ]; then
      case $dest in */report)
        for source do case $source in */report.*) printf 'format=1\n' > "$source" ;; esac; done ;;
      esac
    fi ;;
  mv)
    source= dest=
    for arg; do source=$dest; dest=$arg; done
    case ${FAIL-}:$dest in release_move:*/.imp-install-rollback.*/release) exit 96 ;; esac
    # The phase transition is the first point after installer exit and before verification.
    if [ -n "${POST-}" ]; then
      case $dest in */phase)
        if [ "$(cat "$source")" = post_verify ]; then
          case $POST in
            version) printf '0.0.0\n' > "$HOME/.local/share/imp/current/VERSION" ;;
            runtime) rm -- "$HOME/.local/share/imp/current/bin/imp-server" ;;
            readiness) chmod g+w "$HOME/.config" ;;
            direct-credential) : > "$HOME/.config/imp/gateway.env" ;;
            direct-gateway) : > "$IMP_TEST_UNITS/active-imp-gateway.service" ;;
            inactive) rm -- "$IMP_TEST_UNITS/active-imp-feed.service" ;;
          esac
        fi ;;
      esac
    fi ;;
esac
exec "$REAL/$name" "$@"
'''

EVENT = '''
import json, os, signal, socket, sys
with socket.socket(socket.AF_UNIX) as control:
    def sent_term(*_):
        control.sendall(b"term\\n")
    is_timeout = sys.argv[1:] == ["term"]
    if is_timeout:
        signal.signal(signal.SIGTERM, sent_term)
    control.connect(os.environ["BARRIER"])
    control.sendall((json.dumps([os.getpid(), os.getpgrp(), os.getsid(0)]) + "\\n").encode())
    if is_timeout:
        while True:
            signal.pause()
    else:
        assert control.recv(1) == b"+"
'''


def executable(path, text):
    path.write_text(text)
    path.chmod(0o755)


def snapshot(root, *, mtime=False):
    out = {}
    for directory, dirs, files in os.walk(root):
        for name in dirs + files:
            path = Path(directory) / name
            info = path.lstat()
            if path.is_symlink():
                content = os.readlink(path)
            elif path.is_file():
                content = hashlib.sha256(path.read_bytes()).hexdigest()
            else:
                content = None
            out[str(path.relative_to(root))] = (
                stat.S_IMODE(info.st_mode), content, info.st_mtime_ns if mtime else None,
            )
    return out


def lock_held(path):
    with path.open("rb") as handle:
        try:
            fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            return True
    return False


def killed(pid):
    with contextlib.suppress(ProcessLookupError):
        os.killpg(pid, signal.SIGKILL)


class Fixture:
    def __init__(self, base, archive):
        self.base = base
        self.archive = archive
        self.digest = hashlib.sha256(archive.read_bytes()).hexdigest()
        assert archive.with_suffix(".gz.sha256").read_bytes() == f"{self.digest}  {archive.name}\n".encode()
        self.version = re.fullmatch(r"imp-server-(\d+\.\d+\.\d+)-linux-x86_64\.tar\.gz", archive.name)[1]
        self.bundle = base / f"imp-server-{self.version}"
        with tarfile.open(archive, "r:gz") as tar:
            tar.extractall(base, filter="data")
        self.path = base / "path"
        self.path.mkdir()
        self.real = base / "real"
        self.real.mkdir()
        readiness = (DEPLOY / "host-readiness.sh").read_text()
        self.evaluation_tools = re.search(r'^IMP_EVALUATION_TOOLS="([^"]+)"', readiness, re.M)[1].split()
        install_tools = re.search(r'^IMP_INSTALL_TOOLS="([^"]+)"', readiness, re.M)[1].split()
        shims = {"uname", "id", "stat", "getconf", "setsid", "timeout", "tar", "mv", "sync", "ln", "sleep",
                 "systemctl", "curl", "loginctl", *PRIVILEGE}
        for name in set(self.evaluation_tools + install_tools + ["true", "wc"]) | shims:
            tool = shutil.which("gnu" + name, path=os.defpath) or shutil.which(name, path=os.defpath)
            if tool:
                directory = self.real if name in shims else self.path
                (directory / name).symlink_to(tool)
        for name in shims:
            path = self.path / name
            executable(path, "#!/bin/sh\n" + SHIMS)
        systemctl = runpy.run_path(str(ROOT / "scripts/test-installer-connections.py"))["SYSTEMCTL"]
        (self.real / "systemctl").unlink(missing_ok=True)
        executable(self.real / "systemctl", systemctl)
        executable(self.path / "event", f"#!{shutil.which('python3')}\n" + EVENT)
        self.gateway_template = (DEPLOY / "systemd/imp-gateway.service").read_text()
        stock_gateway_check = (
            'imp_stock_gateway_cmp() {\n  cmp -s -- "$1" - <<\'IMP_STOCK_GATEWAY_UNIT\'\n'
            f"{self.gateway_template}IMP_STOCK_GATEWAY_UNIT\n}}\n"
        )
        self.payload = stock_gateway_check + "\n".join((DEPLOY / f).read_text() for f in (
            "host-readiness.sh", "provision-records.sh", "provision.sh",
        ))
        self.contract = json.loads((DEPLOY / "provision-contract.json").read_text())

    def input(self, op, startup, source, digest):
        values = {
            "IMP_OP": op, "IMP_VERSION": self.version, "IMP_SOURCE": source,
            "IMP_ARCHIVE_SHA256": digest or self.digest, "IMP_REQUIRED_KB": 65536,
            "IMP_INSTALL_TIMEOUT": 900, "IMP_INSTALL_KILL_AFTER": 60,
            "IMP_STARTUP_B64": base64.b64encode(os.fsencode(startup)).decode() if startup else "",
        }
        header = "".join(f"{key}='{value}'\n" for key, value in values.items())
        return (header + "unset IMP_SCRIPT\n"
                "IMP_SCRIPT=$(while IFS= read -r imp_line; do printf '%s\\n' \"$imp_line\"; "
                "done <<'IMP_SETUP_PAYLOAD'\n" + self.payload +
                "\nIMP_SETUP_PAYLOAD\n) || exit 1\n"
                '(exec /bin/sh -c "$IMP_SCRIPT" imp-foreground "$IMP_SCRIPT" "$IMP_OP" "$IMP_VERSION" '
                '"$IMP_ARCHIVE_SHA256" "$IMP_SOURCE" "$IMP_STARTUP_B64" "$IMP_REQUIRED_KB" '
                '"$IMP_INSTALL_TIMEOUT" "$IMP_INSTALL_KILL_AFTER")\n').encode()

    @contextlib.contextmanager
    def without(self, *tools):
        for name in tools:
            (self.path / name).rename(self.base / name)
        try:
            yield
        finally:
            for name in tools:
                (self.base / name).rename(self.path / name)

    def site(self, name):
        return Site(self, name)


class Site:
    def __init__(self, fixture, name):
        self.fixture = fixture
        self.root = fixture.base / name
        self.home = self.root / "home"
        self.home.mkdir(mode=0o700, parents=True)
        self.startup = self.home / ".tfrc"
        self.startup.write_bytes(STARTUP)
        self.work = self.home / ".imp-provision"
        self.attempts = self.work / "attempts"
        self.lock = self.home / ".local/state/imp-install.lock"
        self.current = self.home / ".local/share/imp/current"
        self.units = self.root / "units"
        self.units.mkdir()
        self.env = {"HOME": str(self.home), "PATH": str(fixture.path), "LC_ALL": "C",
                    "REAL": str(fixture.real), "ARCHIVE": str(fixture.archive),
                    "SITE": str(self.root), "IMP_TEST_UNITS": str(self.units)}

    @contextlib.contextmanager
    def command(self, op, *, startup=None, source="release", digest=None, prefix=(), **extra):
        manual = op == "manual"
        if op == "install" and startup is None:
            startup = self.startup
        data = b"" if manual else self.fixture.input(op, startup, source, digest)
        argv = self.manual_argv() if manual else [*prefix, "/bin/sh", "-s"]
        # A file keeps input independent of a child blocked at a test barrier.
        with tempfile.TemporaryFile() as body:
            body.write(data)
            body.seek(0)
            process = subprocess.Popen(
                argv, stdin=body, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                env=self.env | extra, start_new_session=True,
            )
            try:
                yield process
            finally:
                if process.poll() is None:
                    killed(process.pid)
                process.communicate(timeout=GUARD)

    def records(self, op, process):
        stdout, stderr = process.communicate(timeout=GUARD)
        assert process.returncode == 0, (self.root.name, process.returncode, stdout, stderr)
        try:
            return validate(self.fixture.contract, op, stdout, self.fixture.version, self.fixture.digest)
        except (AssertionError, KeyError, ValueError):
            print(f"{self.root.name} {op}: {stdout!r}\n{stderr!r}", flush=True)
            for attempt in self.attempts.glob("*"):
                for name in ("phase", "outcome", "runner.log", "install.log", "report"):
                    path = attempt / name
                    if path.is_file():
                        print(f"{path}: {path.read_text(errors='replace')[-2500:]}", flush=True)
            raise

    def run(self, op="probe", **kwargs):
        with self.command(op, **kwargs) as process:
            return self.records(op, process)

    def manual_argv(self, report=None):
        argv = [str(self.fixture.bundle / "install.sh"), "--connection", "ssh", "--fresh-only",
                "--tf-startup", str(self.startup)]
        if report is not None:
            argv += ["--report", str(report)]
        return argv

    def manual(self, *, report=None, **extra):
        return subprocess.run(self.manual_argv(report), env=self.env | extra, stdin=subprocess.DEVNULL,
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=GUARD)

    def existing(self, version):
        release = self.current.parent / "releases" / version
        release.mkdir(parents=True)
        (release / "VERSION").write_text(version + "\n")
        self.current.symlink_to(release)

    def saved(self, name=ATTEMPT_ID):
        for path in (self.work, self.attempts, self.attempts / name):
            path.mkdir(mode=0o700, exist_ok=True)
        return self.attempts / name

    def long_startup(self, size):
        parent = self.home
        while size - len(os.fsencode(parent)) > 200:
            parent /= "é" * 50
        parent.mkdir(parents=True, mode=0o700, exist_ok=True)
        path = parent / ("x" * (size - len(os.fsencode(parent)) - 1))
        path.write_bytes(STARTUP)
        return path

    def no_attempt(self):
        assert not list(self.attempts.glob("*")), self.root.name

    def no_install(self):
        assert not self.current.parent.exists() and not (self.home / ".config/imp").exists()
        assert not (self.home / ".local/state/imp").exists() and self.startup.read_bytes() == STARTUP

    def calls(self):
        log = self.units / "calls.log"
        return log.read_text().splitlines() if log.exists() else []

    def attempt(self, result, state, **expected):
        matches(result, o_disposition=state, **{f"o_{key}": value for key, value in expected.items()})
        attempt = self.attempts / result["admitted"]
        values = {key[2:]: value for key, value in result.items() if key.startswith("o_")}
        parsed = parse_file(attempt / "outcome")
        assert parsed == values, (self.root.name, parsed, values)
        if result["o_report"] == "ok":
            report = {key[2:]: value for key, value in result.items() if key.startswith("r_")}
            assert parse_file(attempt / "report") == report
        retained = state in ("unresolved", "installed_unverified")
        if not retained:
            assert not (attempt / self.fixture.archive.name).exists()
            assert not (attempt / (self.fixture.archive.name + ".sha256")).exists()
            assert not (attempt / self.fixture.bundle.name).exists()
        return attempt

    @contextlib.contextmanager
    def barrier(self, name, **extra):
        path = self.root / "sock"
        with socket.socket(socket.AF_UNIX) as listener:
            listener.settimeout(GUARD)
            listener.bind(str(path))
            listener.listen(1)
            op = "manual" if name == "manual" else "install"
            with self.command(op, BLOCK=name, BARRIER=str(path), **extra) as process:
                peer, _ = listener.accept()
                with peer, peer.makefile("rb") as events:
                    peer.settimeout(GUARD)
                    pid, group, session = json.loads(events.readline())
                    try:
                        yield process, peer, events, pid, group, session
                    finally:
                        if process.poll() is None:
                            killed(group)
                            if session != group:
                                killed(session)
        path.unlink()


def parse_file(path):
    return dict(line.split("=", 1) for line in path.read_text().splitlines())


def matches(actual, **expected):
    diff = {key: (value, actual.get(key)) for key, value in expected.items() if actual.get(key) != value}
    assert not diff, diff


def validate(contract, op, output, version, digest):
    limits = contract["limits"]
    assert len(output) <= limits["stdout_bytes"]
    parts = output.split(b"\n")
    lines = []
    for i, line in enumerate(parts):
        if re.match(rb"IMP1(?=[ \t\r\v\f]|$)", line):
            assert line.startswith(b"IMP1 ") and i < len(parts) - 1
            assert len(line) < limits["record_bytes"]  # Include the newline.
            lines.append(line)
    assert len(lines) >= 2 and lines[0] == f"IMP1 begin={op}".encode()
    assert lines[-1] == f"IMP1 end={op}".encode()
    prefixes = {
        "facts": contract["facts"], "admission": contract["admission"],
        "history": contract["history"],
        "outcome": {"o_" + key: pattern for key, pattern in contract["outcome"].items()},
        "report": {"r_" + key: pattern for key, pattern in contract["report"].items()},
    }
    grammar = {key: pattern for group in prefixes.values() for key, pattern in group.items()}
    records = {}
    for line in lines[1:-1]:
        key, value = line[5:].decode("ascii").split("=", 1)
        assert re.fullmatch(grammar[key], value), (key, value)
        if r"[0-9]{1,3}" in grammar[key] and value != "none":
            assert value == str(int(value)) and int(value) <= 255, (key, value)
        if op == "install" and key not in prefixes["admission"]:
            assert records.keys() & prefixes["admission"].keys()
        if key in prefixes["outcome"] or key in prefixes["report"]:
            assert op == "probe" or "admitted" in records
            assert not records.keys() & (prefixes["facts"].keys() | prefixes["history"].keys())
            if key in prefixes["outcome"]:
                assert not records.keys() & prefixes["report"].keys()
            else:
                assert prefixes["outcome"].keys() <= records.keys()
        if key in contract["repeatable"]:
            previous = records.setdefault(key, [])
            assert value not in previous, (key, value)
            previous.append(value)
        else:
            assert key not in records, key
            records[key] = value
    missing_facts = prefixes["facts"].keys() - records.keys() - set(contract["optional_facts"])
    assert not missing_facts, missing_facts
    present = {group: records.keys() & entries.keys() for group, entries in prefixes.items()}
    state, verdict, lock = (records[key] for key in ("attempt_state", "verdict", "lock"))
    assert (records["attempt_id"] == "none") == (state == "none")
    assert state != "none" or records["attempt_phase"] == "none"
    assert lock != "unsafe" or verdict in ("unsafe_paths", "missing_prerequisites")
    assert (records["imp"] == "present") != (records["imp_version"] == "none")
    assert records["relay"] == "active" or records["health"] == "unchecked"
    missing = records.get("missing", [])
    assert ("user_manager" in missing) == (records["user_manager"] == "unavailable")
    matches(records, **contract["fact_verdicts"].get(verdict, {}))
    owns_lock = bool({"admitted", "invalid_startup_file", "preseed_missing"} & present["admission"])
    assert not owns_lock or lock == "held"
    if verdict == "eligible":
        assert not missing and (lock != "held" or owns_lock)
        assert supported_platform(records)
    if verdict == "unsupported_platform":
        assert not supported_platform(records)
    if op == "probe":
        assert not present["admission"]
        resolved = records["attempt_resolved"]
        assert (resolved == "none") == (state == "none")
        recovery_state = state in ("unresolved", "installed_unverified")
        assert resolved != "yes" or recovery_state
        assert resolved == "yes" or not recovery_state or verdict != "eligible"
        assert present["outcome"] or state in ("none", "unresolved")
    else:
        assert not present["history"]
        assert len(present["admission"]) == 1
        if "admitted" in records:
            assert records["attempt_id"] == records["admitted"]
            assert state not in ("unresolved", "installed_unverified") or verdict == "needs_recovery"
            assert present["outcome"] or state == "unresolved"
        else:
            assert not present["outcome"] and not present["report"]
            assert records.get("refused", "eligible") == verdict
    if present["outcome"]:
        assert present["outcome"] == prefixes["outcome"].keys()
        assert records["o_report"] != "ok" or present["report"] == prefixes["report"].keys()
        assert records["o_report"] == "ok" or not present["report"]
        check_outcome(contract, records, version if op == "install" else None,
                      digest if op == "install" else None)
    else:
        assert not present["report"]
    return records


def supported_platform(records):
    if (records["kernel"], records["arch"]) != ("linux", "x86_64"):
        return False
    major, sep, minor = records["glibc"].partition(".")
    if not sep or not (2 <= int(major) <= 2**63 - 1) or (
        int(major) == 2 and not 36 <= int(minor) <= 2**63 - 1
    ):
        return False
    major, _, minor = records["os_version"].partition(".")
    if not major.isdigit() or (minor and not minor.isdigit()) or int(major) > 2**63 - 1:
        return False
    if records["os_id"] == "debian":
        return int(major) >= 12
    return records["os_id"] == "ubuntu" and (
        int(major) > 24 or (int(major) == 24 and 4 <= int(minor or "0") <= 2**63 - 1)
    )


def check_outcome(contract, records, version, digest):
    matches(records, o_attempt=records["attempt_id"], o_disposition=records["attempt_state"])
    assert digest is None or records["o_archive_sha256"] in ("none", digest)
    assert any(all(re.fullmatch(pattern, records["o_" + key]) for key, pattern in row.items())
               for row in contract["outcome_rows"]), records
    stage, reason, exit_code, report = (
        records[key] for key in ("o_stage", "o_reason", "o_install_exit", "o_report")
    )
    if stage in ("admission", "download", "verify", "extract"):
        assert all(re.fullmatch(pattern, records["o_" + key])
                   for key, pattern in contract["preinstall_reasons"][reason].items())
    elif stage == "install":
        if reason == "installer_refused":
            assert exit_code in ("1", "3", "76") and report == "ok"
        elif reason == "installer_busy":
            assert exit_code == "75" and report == "ok"
        elif reason == "installer_timeout":
            assert exit_code in ("124", "137") and report in ("missing", "invalid")
        else:
            assert reason == "installer_failed" and exit_code not in ("0", "4", "124", "137")
            assert exit_code != "none" or report in ("missing", "invalid")
    else:
        if stage == "done":
            matches(records, o_reason="none", o_verified="yes", o_disposition="installed")
        else:
            matches(records, o_stage="post_verify", o_reason="post_verify_failed",
                    o_verified="no", o_disposition="installed_unverified")
        assert report == "ok" or records["o_capture"] == "unknown"
    if report == "ok":
        check_report(records, version)


def check_report(records, version):
    matches(records, r_mode="fresh_only", r_transaction=records["o_transaction"],
            r_mutation=records["o_mutation"], r_rollback=records["o_rollback"])
    if records["r_version"] == "unknown":
        matches(records, r_transaction="not_completed", r_mutation="none", r_rollback="not_needed")
    elif version is not None:
        matches(records, r_version=version)
    if records["r_transaction"] == "completed":
        hook = records["r_hook"]
        matches(records, r_exit="0", r_mutation="started", r_rollback="not_needed", r_services="active",
                r_startup="modified" if hook == "inserted" else "unchanged")
        assert all(records[key] != "not_reached" for key in ("r_relay_health", "r_linger", "r_hook"))
        flagged = any(records[f"r_hook_{flag}"] == "1" for flag in ("bom", "legacy", "multiple"))
        mapped = {"inserted": "inserted", "exact": "present", "existing": "present"}
        matches(records, o_capture="review_required" if flagged else mapped.get(hook, "review_required"))
    else:
        assert records["r_exit"] not in ("0", "4")
        matches(records, r_exit=records["o_install_exit"], r_services="not_reached",
                r_relay_health="not_reached", r_linger="not_reached")
        mutation, rollback, startup = (records[key] for key in ("r_mutation", "r_rollback", "r_startup"))
        if mutation == "none":
            assert (rollback, startup, records["r_hook"]) == ("not_needed", "unchanged", "not_reached")
        elif rollback == "complete":
            assert startup in ("unchanged", "restored")
        else:
            assert rollback in ("incomplete", "services_unconfirmed")
            assert startup in ("unchanged", "restored", "unknown")


def traced_install(site, *, runtime=True):
    trace = site.root / "exec.trace"
    strace = shutil.which("strace")
    assert strace, "strace is required for the fresh guided-install privilege proof"
    result = site.run("install", prefix=(strace, "--seccomp-bpf", "--kill-on-exit", "-f", "-s", "512",
                                         "-e", "trace=execve,execveat", "-e", "signal=none", "-o", str(trace)))
    assert not (site.root / "privilege").exists()
    calls = trace.read_text().splitlines()
    names = re.findall(r'\bexecve(?:at)?\((?:[^,]+, )?"([^"]+)"', "\n".join(calls))
    assert not set(PRIVILEGE).intersection(Path(path).name for path in names), names
    assert not any(re.search(r'\bexecve(?:at)?\(.*(?<!\\)"direct-edge"', call) for call in calls)
    assert any('"/bin/sh", "-s"' in call for call in calls)
    assert any('"bundle-check"' in call for call in calls) == runtime
    assert any('"runtime-check"' in call for call in calls) == runtime
    return result


def fresh(f):
    s = f.site("fresh")
    before = snapshot(s.home, mtime=True)
    matches(s.run(), verdict="eligible", imp="absent", lock="absent", attempt_id="none", tfrc="present")
    assert snapshot(s.home, mtime=True) == before
    assert all(call.split()[0] in ("show", "is-active", "is-enabled", "show-environment") for call in s.calls())
    assert not s.work.exists() and not s.lock.exists()
    result = traced_install(s)
    attempt = s.attempt(result, "installed", transaction="completed", reason="none", install_exit="0",
                        report="ok", capture="inserted", verified="yes", services="active", health="ok",
                        archive_sha256=f.digest)
    matches(result, r_hook="inserted", r_startup="modified", imp="present",
            imp_version=f.version, verdict="existing_installation", direct="no")
    assert s.startup.read_bytes() == HOOK + STARTUP
    backup, = s.home.glob(".tfrc.imp-backup.*")
    assert backup.read_bytes() == STARTUP
    assert (attempt / "install.log").is_file() and (attempt / "runner.log").is_file()
    assert (s.current / "VERSION").read_text().strip() == f.version
    assert (s.home / ".config/systemd/user/imp-gateway.service").read_text() == f.gateway_template
    assert not lock_held(s.lock)
    before = snapshot(s.home, mtime=True)
    matches(s.run(), verdict="existing_installation", imp_version=f.version, attempt_state="installed", direct="no")
    matches(s.run("install"), refused="existing_installation", imp_version=f.version)
    assert snapshot(s.home, mtime=True) == before

    s = f.site("preseeded")
    matches(s.run("install", source="preseeded"), preseed_missing="1")
    s.no_attempt()
    incoming = s.work / "incoming"
    s.work.mkdir(mode=0o700, exist_ok=True)
    incoming.mkdir(mode=0o700)
    linked = incoming / f.archive.name
    linked.symlink_to(f.archive)
    matches(s.run("install", source="preseeded"), refused="unsafe_paths")
    s.no_attempt()
    linked.unlink()
    shutil.copyfile(f.archive, incoming / f.archive.name)
    before = snapshot(incoming, mtime=True)
    s.attempt(s.run("install", source="preseeded"), "installed", verified="yes", archive_sha256=f.digest)
    assert snapshot(incoming, mtime=True) == before and not (s.root / "acquisition").exists()


def refusals(f):
    for name in ("other-version", "direct"):
        s = f.site(name)
        version = "0.0.0" if name == "other-version" else f.version
        s.existing(version)
        if name == "direct":
            gateway = s.home / ".config/imp/gateway.env"
            gateway.parent.mkdir(parents=True)
            gateway.write_bytes(b"fixture credential bytes\n")
            (s.units / "active-imp-gateway.service").touch()
        before = snapshot(s.home, mtime=True)
        matches(s.run(), verdict="existing_installation", imp_version=version)
        result = traced_install(s, runtime=False) if name == "direct" else s.run("install")
        matches(result, refused="existing_installation", imp_version=version)
        assert snapshot(s.home, mtime=True) == before and not (s.root / "privilege").exists()
        assert all(not call.startswith(("start ", "stop ", "enable ", "disable ", "restart "))
                   for call in s.calls())
        s.no_attempt()

    # The real distro matrix also runs in test-host-readiness.py's Debian/Ubuntu images.
    for flag, verdict, rc in (("ROOT_ACCOUNT", "unsupported_account", 1),
                              ("BAD_ARCH", "unsupported_platform", 1),
                              ("OLD_GLIBC", "unsupported_platform", 3)):
        s = f.site(flag)
        before = snapshot(s.home)
        env = {flag: "yes"}
        matches(s.run(**env), verdict=verdict)
        matches(s.run("install", **env), refused=verdict)
        assert snapshot(s.home) == before
        manual = s.manual(**env)
        assert manual.returncode == rc, manual.stdout
        s.no_attempt()
        s.no_install()

    for tool in f.evaluation_tools:
        s = f.site("missing-" + tool)
        with f.without(tool):
            result = s.run()
            matches(result, verdict="missing_prerequisites")
            assert tool in result["missing"]
            if tool == "systemctl":
                matches(result, imp="unknown")
            refused = s.run("install")
            matches(refused, refused="missing_prerequisites")
        assert not s.lock.exists() and not s.work.exists()
    s = f.site("missing-install-tools")
    with f.without("tar", "gzip", "cat"):
        result = s.run()
        matches(result, verdict="missing_prerequisites")
        assert set(result["missing"]) == {"tar", "gzip", "cat"}
        matches(s.run("install"), refused="missing_prerequisites")
    s = f.site("no-manager")
    matches(s.run(NO_MANAGER="yes"), verdict="missing_prerequisites", user_manager="unavailable")
    result = s.run("install", NO_MANAGER="yes")
    matches(result, refused="missing_prerequisites")
    assert "user_manager" in result["missing"]
    s.no_attempt()


def direct_observation(f):
    # Give the probe a private system marker path without changing the shipped archive.
    payload = f.payload.replace("/etc/imp", '"$SITE/system-imp"')
    with patch.object(f, "payload", payload):
        for kind in ("absent", "credential", "unit-file", "loaded", "active", "stock",
                     "stock-enabled", "stock-override", "marker", "inaccessible"):
            s = f.site("direct-" + kind)
            system_dir = s.root / "system-imp"
            system_dir.mkdir()
            marker = system_dir / "direct-edge.json"
            if kind == "credential":
                credential = s.home / ".config/imp/gateway.env"
                credential.parent.mkdir(parents=True)
                os.mkfifo(credential, 0o600)  # Only metadata may be inspected.
            if kind == "unit-file" or kind.startswith("stock"):
                unit = s.home / ".config/systemd/user/imp-gateway.service"
                unit.parent.mkdir(parents=True)
                unit.write_text(f.gateway_template if kind.startswith("stock") else "# Custom gateway unit\n")
                if kind == "stock-override":
                    overrides = unit.with_name(unit.name + ".d")
                    overrides.mkdir()
                    (overrides / "override.conf").touch()
                if kind == "stock-enabled":
                    (s.units / "enabled-imp-gateway.service").touch()
            if kind in ("loaded", "active"):
                (s.units / (kind + "-imp-gateway.service")).touch()
            if kind in ("marker", "inaccessible"):
                marker.touch()
            if kind == "inaccessible":
                system_dir.chmod(0o600)
            before = snapshot(s.home, mtime=True)
            try:
                direct, verdict = {
                    "absent": ("no", "eligible"),
                    "stock": ("no", "existing_installation"),
                    "inaccessible": ("unknown", "indeterminate"),
                }.get(kind, ("yes", "existing_installation"))
                matches(s.run(), direct=direct, verdict=verdict)
            finally:
                if kind == "inaccessible":
                    system_dir.chmod(0o700)
            assert snapshot(s.home, mtime=True) == before
            assert not s.work.exists() and not s.lock.exists()


def paths(f):
    for kind in ("work-link", "work-mode", "work-writable", "attempts-link", "attempts-mode",
                 "lock-link", "lock-parent-link", "lock-writable"):
        s = f.site(kind)
        target = s.root / "target"
        target.mkdir(mode=0o700)
        (target / "sentinel").write_bytes(b"untouched\n")
        if kind.startswith("work-"):
            path = s.work
        elif kind.startswith("attempts-"):
            s.work.mkdir(mode=0o700)
            path = s.attempts
        else:
            s.lock.parent.parent.mkdir(mode=0o775 if kind == "lock-writable" else 0o700)
            if kind == "lock-parent-link":
                path = s.lock.parent
            else:
                s.lock.parent.mkdir(mode=0o700)
                path = s.lock
        if kind == "lock-writable":
            s.lock.parent.parent.chmod(0o775)
        elif kind.endswith("-link"):
            path.symlink_to(target / "sentinel" if kind == "lock-link" else target)
        else:
            path.mkdir()
            path.chmod(0o775 if kind == "work-writable" else 0o755)
        before = snapshot(s.home, mtime=True)
        outside = snapshot(target, mtime=True)
        matches(s.run(), verdict="unsafe_paths")
        matches(s.run("install"), refused="unsafe_paths")
        if kind.startswith("lock-"):
            manual = s.manual()
            assert manual.returncode == 76, manual.stdout
        assert snapshot(s.home, mtime=True) == before and snapshot(target, mtime=True) == outside

    for name, reason in (("missing", "missing"), ("directory", "not_regular"), ("link", "symlink"),
                         ("foreign-owner", "not_owned"), ("read-only", "not_writable"),
                         ("unsafe-parent", "invalid_path"), ("linked-parent", "invalid_path"),
                         ("empty", "invalid_path"), ("relative", "invalid_path"), ("nul", "invalid_path"),
                         ("newline", "invalid_path"), ("tab", "invalid_path"), ("del", "invalid_path"),
                         ("unicode-control", "invalid_path"), ("long", "invalid_path"),
                         ("long-expanded", "invalid_path")):
        s = f.site("startup-" + name)
        path = s.home / "startup test"
        if name == "empty":
            path = ""
        elif name == "relative":
            path = s.startup.name
        elif name == "nul":
            path = str(s.startup) + "\0"
        elif name in ("newline", "tab", "del", "unicode-control"):
            path = path.with_name(path.name + {"newline": "\n", "tab": "\t", "del": "\x7f",
                                              "unicode-control": "\u0085"}[name])
            path.write_bytes(STARTUP)
        elif name in ("long", "long-expanded"):
            path = s.long_startup(1025)
            if name == "long-expanded":
                path = f"~/{path.relative_to(s.home)}"
                assert len(os.fsencode(path)) <= 1024
        elif name == "foreign-owner":
            path = Path("/etc/passwd")
        elif name == "directory":
            path.mkdir()
        elif name == "link":
            path.symlink_to(s.startup)
        elif name == "read-only":
            path.touch(mode=0o400)
        elif name == "unsafe-parent":
            path.mkdir()
            path.chmod(0o775)
            path /= "chosen"
            path.touch()
        elif name == "linked-parent":
            real = s.home / "real"
            real.mkdir()
            (real / "chosen").touch()
            path.symlink_to(real)
            path /= "chosen"
        matches(s.run("install", startup=path), invalid_startup_file=reason, verdict="eligible", lock="held")
        s.no_attempt()
        s.no_install()
    s = f.site("reserved-startup")
    s.lock.parent.mkdir(parents=True)
    s.lock.write_bytes(b"lock\n")
    incoming = s.work / "incoming" / f.archive.name
    s.work.mkdir(mode=0o700)
    incoming.parent.mkdir(mode=0o700)
    incoming.write_bytes(b"preseed\n")
    backup = s.home / "startup.imp-backup.12345678"
    backup.write_bytes(STARTUP)
    link = s.home / "incoming-link"
    link.symlink_to(incoming.parent)
    before = snapshot(s.home, mtime=True)
    for path in (s.lock, incoming, backup, link / incoming.name,
                 f"{incoming.parent}/./{incoming.name}", f"{s.home}//.local/state/imp-install.lock"):
        matches(s.run("install", startup=path), invalid_startup_file="invalid_path")
    assert snapshot(s.home, mtime=True) == before
    for protected in (s.lock, incoming, backup):
        alias = s.home / f"alias-{protected.name}"
        alias.hardlink_to(protected)
        before = snapshot(s.home, mtime=True)
        matches(s.run("install", startup=alias), invalid_startup_file="invalid_path")
        assert snapshot(s.home, mtime=True) == before
    s.no_attempt()
    s.no_install()

    s = f.site("historical-record-startup")
    outcome = s.attempt(s.run("install", FAIL="download"), "failed_no_changes") / "outcome"
    before = snapshot(s.home, mtime=True)
    matches(s.run("install", startup=outcome), invalid_startup_file="invalid_path")
    assert snapshot(s.home, mtime=True) == before
    s.no_install()

    s = f.site("rollback-evidence-startup")
    evidence = s.home / ".imp-install-rollback.saved"
    evidence.mkdir(mode=0o700)
    (evidence / "file").write_bytes(STARTUP)
    before = snapshot(s.home, mtime=True)
    matches(s.run("install", startup=evidence / "file"), refused="needs_recovery")
    assert snapshot(s.home, mtime=True) == before
    s.no_attempt()
    s.no_install()


    for name in ("existing", "link", "linked-parent", "writable-parent"):
        s = f.site("report-" + name)
        path = s.home / "report"
        if name == "existing":
            path.write_bytes(b"unchanged\n")
        elif name == "link":
            path.symlink_to(s.startup)
        elif name == "linked-parent":
            real = s.home / "reports"
            real.mkdir()
            path.symlink_to(real)
            path /= "r"
        else:
            path.mkdir()
            path.chmod(0o775)
            path /= "r"
        before = snapshot(s.home, mtime=True)
        manual = s.manual(report=path)
        assert manual.returncode == 1 and b"--report must be an absolute path" in manual.stdout, manual.stdout
        assert snapshot(s.home, mtime=True) == before


def capture(f):
    s = f.site("literal-startup")
    chosen = s.home / "startup '\";$(printf literal) [*] `id` café \\"
    chosen.write_bytes(STARTUP)
    s.attempt(s.run("install", startup=f"~/{chosen.name}"), "installed", capture="inserted")
    assert s.startup.read_bytes() == STARTUP and chosen.read_bytes() == HOOK + STARTUP
    backup, = s.home.glob("startup *.imp-backup.*")
    assert backup.read_bytes() == STARTUP
    assert set(p.name for p in s.home.iterdir()) == {chosen.name, backup.name, ".tfrc", ".config", ".local",
                                                   ".imp-provision"}

    s = f.site("boundary-startup")
    chosen = s.long_startup(1024)
    s.attempt(s.run("install", startup=f"~/{chosen.relative_to(s.home)}"), "installed", capture="inserted")
    assert s.startup.read_bytes() == STARTUP and chosen.read_bytes() == HOOK + STARTUP

    for label, content, hook, flag in (
        ("exact", HOOK + STARTUP, "exact", None),
        ("existing", b"  " + HOOK + STARTUP, "existing", None),
        ("nested", b"/load ~/nested.tf\n" + STARTUP, "nested", None),
        ("require", b"/require something\n" + STARTUP, "review", None),
        ("bom", b"\xef\xbb\xbf" + STARTUP, "review", "r_hook_bom"),
        ("legacy", b"world x localhost 4000\n", "review", "r_hook_legacy"),
        ("multiple", HOOK + HOOK + STARTUP, "exact", "r_hook_multiple"),
    ):
        s = f.site("capture-" + label)
        s.startup.write_bytes(content)
        if label == "nested":
            (s.home / "nested.tf").write_bytes(HOOK)
        result = s.run("install")
        state = "present" if label in ("exact", "existing") else "review_required"
        s.attempt(result, "installed", capture=state, verified="yes")
        matches(result, r_hook=hook, r_startup="unchanged", **({flag: "1"} if flag else {}))
        matches(s.run(), attempt_state="installed", o_capture=state, r_hook=hook)
        assert s.startup.read_bytes() == content and not list(s.home.glob("*.imp-backup.*"))


def acquisition(f):
    for reason, stage, flags in (
        ("launch_failed", "admission", {"FAIL": "launch"}),
        ("download_failed", "download", {"FAIL": "download"}),
        ("digest_mismatch", "verify", {"digest": "0" * 64}),
        ("sidecar_mismatch", "verify", {"FAIL": "sidecar"}),
        ("extract_failed", "extract", {"FAIL": "extract"}),
        ("installer_busy", "install", {"FAIL": "installer_busy"}),
    ):
        s = f.site(reason)
        result = s.run("install", **flags)
        attempt = s.attempt(result, "failed_no_changes", reason=reason, stage=stage, mutation="none")
        s.no_install()
        if stage != "install":
            assert not (attempt / "install.log").exists() and not (attempt / "report").exists()
            assert (s.root / "extraction").exists() == (stage == "extract")
        else:
            matches(result, r_version="unknown", r_exit="75", o_install_exit="75", o_report="ok")
        if reason == "digest_mismatch":
            assert (s.root / "acquisition").read_text().splitlines() == [
                f"https://github.com/i-mud/imp/releases/download/v{f.version}/{f.archive.name}{suffix}"
                for suffix in ("", ".sha256")
            ]
        if reason == "download_failed":
            before = snapshot(attempt, mtime=True)
            matches(s.run("install", FAIL="prior-outcome-sync"), refused="needs_recovery")
            assert set(s.attempts.iterdir()) == {attempt}
            s.attempt(s.run("install"), "installed", verified="yes")
            assert snapshot(attempt, mtime=True) == before

    s = f.site("ambiguous-launch")
    result = s.run("install", FAIL="ambiguous_launch")
    matches(result, attempt_state="unresolved", verdict="needs_recovery", imp="absent")
    attempt = s.attempts / result["admitted"]
    assert not (attempt / "started").exists() and not (attempt / "outcome").exists()
    matches(s.run("install"), refused="needs_recovery")
    s.no_install()


def races(f):
    s = f.site("racing-manual")
    assert s.run()["verdict"] == "eligible"
    with s.barrier("download") as (process, unblock, *_):
        assert lock_held(s.lock)
        matches(s.run(), lock="held", verdict="install_in_progress", attempt_state="unresolved")
        run = s.manual()
        assert run.returncode == 75, run.stdout
        # Older installer releases ignored fd 8; model the footprint they could leave.
        s.existing(f.version)
        before = snapshot(s.current.parent, mtime=True)
        unblock.sendall(b"+")
        result = s.records("install", process)
    s.attempt(result, "failed_no_changes", reason="installer_refused", install_exit="3",
              report="ok", mutation="none", rollback="not_needed")
    assert snapshot(s.current.parent, mtime=True) == before and not lock_held(s.lock)

    s = f.site("manual-first")
    with s.barrier("manual") as (process, unblock, *_):
        assert lock_held(s.lock)
        matches(s.run(), lock="held", verdict="install_in_progress")
        matches(s.run("install"), refused="install_in_progress")
        s.no_attempt()
        unblock.sendall(b"+")
        out, _ = process.communicate(timeout=GUARD)
        assert process.returncode == 0, out
    assert not lock_held(s.lock)


def rollbacks(f):
    restart = {"IMP_TEST_FAIL_RESTART": "imp-feed.service"}
    for failure, extra, state, report, rollback in (
        ("rollback", {}, "failed_rolled_back", "ok", "complete"),
        ("service-unconfirmed", {"IMP_TEST_FAIL_DISABLE": "yes"}, "unresolved", "ok", "services_unconfirmed"),
        ("incomplete", {"IMP_TEST_STATE_FILE": "yes"}, "unresolved", "ok", "incomplete"),
        ("release-move-unconfirmed", {"FAIL": "release_move"}, "unresolved", "ok", "incomplete"),
        ("startup-corruption", {"IMP_TEST_TAMPER_BACKUP": "yes"}, "unresolved", "ok", "incomplete"),
        ("rollback-not-flushed", {"FAIL": "rollback_sync"}, "unresolved", "invalid", "unknown"),
        ("report-absent-on-failure", {"FAIL": "report_file"}, "unresolved", "missing", "unknown"),
        ("report-invalid-on-failure", {"FAIL": "report_invalid"}, "unresolved", "invalid", "unknown"),
        ("report-visible-on-failure", {"FAIL": "report_visible"}, "failed_rolled_back", "ok", "complete"),
        ("report-unconfirmed-on-failure", {"FAIL": "report_unconfirmed"}, "unresolved", "invalid", "unknown"),
    ):
        s = f.site(failure)
        result = s.run("install", **restart, **extra)
        attempt = s.attempt(result, state, reason="installer_failed", report=report, rollback=rollback)
        if rollback in ("incomplete", "services_unconfirmed"):
            evidence, = s.home.glob(".imp-install-rollback.*")
            saved, = s.home.glob(".tfrc.imp-backup.*")
            expected = STARTUP + b"tampered\n" if failure == "startup-corruption" else STARTUP
            assert saved.read_bytes() == expected and (evidence / "files").is_dir()
            assert list(evidence.glob("release/VERSION")) or list(s.home.glob(".local/share/imp/releases/*/VERSION"))
            assert (attempt / f.archive.name).is_file()
        else:
            s.no_install()
            assert not list(s.home.glob(".imp-install-rollback.*")) and not list(s.home.glob(".tfrc.imp-backup.*"))
            assert not list(s.units.glob("active-*")) and not list(s.units.glob("enabled-*"))
            assert not (s.home / ".config").exists() and not (s.home / ".local/bin").exists()
        if failure.startswith(("report-visible", "report-unconfirmed")):
            assert (s.root / "report-visible").is_file() and (attempt / "report").is_file()
        if state == "unresolved":
            matches(s.run(), verdict="needs_recovery", attempt_state="unresolved")
            matches(s.run("install"), refused="needs_recovery")
        else:
            matches(result, r_startup="restored")
            before = snapshot(attempt, mtime=True)
            matches(s.run(), verdict="eligible", imp="absent", attempt_state="failed_rolled_back")
            s.attempt(s.run("install"), "installed", verified="yes")
            assert snapshot(attempt, mtime=True) == before


def verification(f):
    for failure, report, exit_code, hook in (
        ("report_file", "missing", "4", "unknown"),
        ("report_dir", "invalid", "4", "unknown"),
        ("report_invalid", "invalid", "0", "unknown"),
        ("report_visible", "ok", "4", "inserted"),
        ("report_unconfirmed", "invalid", "4", "unknown"),
    ):
        s = f.site(failure)
        result = s.run("install", FAIL=failure)
        attempt = s.attempt(result, "installed", transaction="completed", report=report,
                            install_exit=exit_code, capture=hook, verified="yes")
        assert s.startup.read_bytes() == HOOK + STARTUP
        matches(s.run(), attempt_state="installed", o_report=report, o_capture=hook)
        if failure == "report_dir":
            assert (attempt / "report").is_dir() and not list((attempt / "report").iterdir())
        if failure in ("report_visible", "report_unconfirmed"):
            assert (s.root / "report-visible").is_file()
            matches(parse_file(attempt / "report"), transaction="completed", exit="0")

    for problem in ("version", "runtime", "readiness", "direct-credential", "direct-gateway",
                    "inactive", "failed", "converges"):
        s = f.site("post-" + problem)
        result = s.run("install", POST=problem, HEALTH=problem)
        if problem in ("direct-credential", "direct-gateway"):
            matches(result, direct="yes")
        if problem in ("version", "runtime", "readiness", "direct-credential", "direct-gateway"):
            attempt = s.attempt(result, "installed_unverified", transaction="completed",
                                verified="no", reason="post_verify_failed", stage="post_verify")
            assert (attempt / f.archive.name).is_file() and (attempt / f.bundle.name).is_dir()
            matches(s.run("install"), refused="unsafe_paths" if problem == "readiness" else "needs_recovery")
        else:
            s.attempt(result, "installed", transaction="completed", verified="yes",
                      services="inactive" if problem == "inactive" else "active",
                      health="failed" if problem == "failed" else "ok")
            assert (s.root / "health").read_text().count("\n") == (4 if problem == "converges" else 6)
        if problem == "converges":
            matches(result, r_relay_health="unavailable", o_health="ok", health="failed")

    for failure in ("outcome_dir", "outcome_dir_sync"):
        s = f.site(failure)
        result = s.run("install", FAIL=failure)
        matches(result, attempt_state="unresolved", verdict="needs_recovery")
        assert "o_disposition" not in result
        path = s.attempts / result["admitted"] / "outcome"
        if failure == "outcome_dir":
            assert path.is_dir() and not list(path.iterdir())
        else:
            assert not path.exists()
        assert (path.parent / f.archive.name).is_file()
        matches(s.run(), attempt_state="unresolved", verdict="needs_recovery")


def interrupted(f):
    for phase in ("download", "extract", "install"):
        s = f.site("killed-" + phase)
        with s.barrier(phase) as (process, _, _, _, group, session):
            assert group == session and lock_held(s.lock)
            observed = s.run()
            matches(observed, lock="held", attempt_state="unresolved", attempt_phase=phase,
                    attempt_resolved="no", verdict="install_in_progress")
            assert "o_attempt" not in observed and "r_version" not in observed
            attempt = s.attempts / observed["attempt_id"]
            killed(session)
            result = s.records("install", process)
        matches(result, attempt_state="unresolved", attempt_phase=phase, verdict="needs_recovery")
        # A killed helper can retain fd 8 until it exits even after wait returns for the runner.
        subprocess.run(["flock", "-w", str(GUARD), str(s.lock), "true"], env=s.env, check=True, timeout=GUARD)
        assert not (attempt / "outcome").exists()
        s.no_install()
        matches(s.run(), attempt_state="unresolved", attempt_phase=phase, attempt_resolved="no",
                verdict="needs_recovery", imp="absent")
        matches(s.run("install"), refused="needs_recovery")
        # Only the operator's reviewed marker, not absence of a footprint, releases the gate.
        (attempt / "resolved").touch(mode=0o600)
        matches(s.run(), attempt_state="unresolved", attempt_resolved="yes", verdict="eligible")
        before = snapshot(attempt, mtime=True)
        s.attempt(s.run("install"), "installed", verified="yes")
        assert snapshot(attempt, mtime=True) == before

    s = f.site("timeout-child")
    with s.barrier("timeout") as (process, _, events, pid, timeout_pid, session):
        assert timeout_pid != session and lock_held(s.lock)
        fd = os.pidfd_open(pid)
        try:
            # Inject the exact timer signals into real coreutils timeout, but only
            # once its uncooperative child has reached the relevant barrier.
            os.kill(timeout_pid, signal.SIGALRM)
            assert events.readline() == b"term\n"
            assert not select.select([fd], [], [], 0)[0] and lock_held(s.lock)
            os.kill(timeout_pid, signal.SIGALRM)
            assert select.select([fd], [], [], GUARD)[0]
            result = s.records("install", process)
            assert not lock_held(s.lock)
        finally:
            os.close(fd)
    s.attempt(result, "unresolved", reason="installer_timeout", install_exit="137", mutation="unknown",
              rollback="unknown", report="missing")
    matches(s.run(), attempt_state="unresolved", verdict="needs_recovery")
    matches(s.run("install"), refused="needs_recovery")


def fact_coherence(f):
    for race, expected in (
        ("appears", {"imp": "present", "imp_version": "invalid"}),
        ("disappears", {"imp": "absent", "imp_version": "none"}),
        ("platform", {"glibc": "2.35"}),
        ("direct", {"imp": "absent", "direct": "yes"}),
        ("manager", {"user_manager": "unavailable", "missing": ["user_manager"]}),
    ):
        s = f.site("fact-race-" + race)
        if race == "disappears":
            (s.home / ".local/state/imp").mkdir(parents=True)
        matches(s.run(FACT_RACE=race), verdict="indeterminate", **expected)
        s.no_attempt()

    s = f.site("fact-race-refusal")
    result = s.run("install", source="preseeded", FACT_RACE="refusal")
    matches(result, refused="indeterminate", verdict="indeterminate", user_manager="unavailable")
    assert "preseed_missing" not in result
    s.no_attempt()


def corrupt_records(f):
    corpus = ROOT / "tests/fixtures/provision-records"
    binding = ("1.2.3", "a" * 64)
    for op, good_name, bad_name in (
        ("install", "valid-install.txt", "invalid.json"),
        ("probe", "valid-history.txt", "invalid-history.json"),
        ("probe", "valid-probe.txt", "invalid-probe.json"),
        ("install", "valid-incomplete-rollback.txt", "invalid-incomplete-rollback.json"),
    ):
        good = (corpus / good_name).read_text()
        valid = validate(f.contract, op, good.encode(), *binding)

        def check_disk(wire, site, expected_report):
            saved = site.saved(valid["attempt_id"])
            for kind, prefix in (("report", "IMP1 r_"), ("outcome", "IMP1 o_")):
                (saved / kind).write_text("".join(
                    line.removeprefix(prefix) + "\n"
                    for line in wire.splitlines() if line.startswith(prefix)
                ))
            result = site.run()
            matches(result, attempt_state="unresolved", verdict="needs_recovery")
            assert ("r_format" in result) == expected_report

        check_rollback = good_name == "valid-incomplete-rollback.txt"
        if check_rollback:
            check_disk(good, f.site("valid-disk-rollback"), True)
        for i, case in enumerate(json.loads((corpus / bad_name).read_text())):
            assert good.count(case["from"]) == 1, case["name"]
            changed = good.replace(case["from"], case["to"], 1)
            try:
                validate(f.contract, op, changed.encode(), *binding)
            except (AssertionError, KeyError, ValueError):
                pass
            else:
                raise AssertionError(f"accepted malformed wire fixture: {case['name']}")
            if check_rollback:
                check_disk(changed, f.site(f"invalid-disk-rollback-{i}"), False)

    baseline = f.site("outcome-baseline")
    result = baseline.run("install", FAIL="download")
    terminal = baseline.attempt(result, "failed_no_changes")
    data = (terminal / "outcome").read_text().replace(result["admitted"], ATTEMPT_ID)
    for name, body in (
        ("unpublished", None),
        ("empty", ""),
        ("incomplete", data[:17]),
        ("missing-key", data.removesuffix("disposition=failed_no_changes\n")),
        ("duplicate", data + "format=1\n"),
        ("bad-id", data.replace(ATTEMPT_ID, "20000101T000000Z-00000000")),
        ("inconsistent", data.replace("mutation=none", "mutation=started")),
        ("missing-lf", data.removesuffix("\n")),
    ):
        s = f.site("outcome-" + name)
        saved = s.saved()
        if body is not None:
            (saved / "outcome").write_text(body)
        # Newer valid evidence cannot supersede older unresolved evidence.
        later = "20000102T000000Z-00000002"
        (s.saved(later) / "outcome").write_text(data.replace(ATTEMPT_ID, later))
        before = snapshot(s.home, mtime=True)
        matches(s.run(), imp="absent", verdict="needs_recovery", attempt_state="unresolved", attempt_id=ATTEMPT_ID)
        matches(s.run("install"), refused="needs_recovery")
        assert snapshot(s.home, mtime=True) == before


def history(f):
    s = f.site("history-uninstall")
    result = s.run("install")
    attempt = s.attempt(result, "installed")
    evidence = {key: value for key, value in result.items() if key.startswith(("o_", "r_"))}
    before = snapshot(s.home, mtime=True)
    matches(s.run(), attempt_resolved="no", verdict="existing_installation", **evidence)
    assert snapshot(s.home, mtime=True) == before

    # A previous archive/version is evidence about its attempt, not today's candidate or health.
    older = f.site("history-prior-release")
    older.existing(f.version)
    saved = older.saved()
    old_version = "0.0.0" if f.version != "0.0.0" else "0.0.1"
    other_digest = "0" * 64 if f.digest != "0" * 64 else "1" * 64
    (saved / "outcome").write_text((attempt / "outcome").read_text().replace(
        result["admitted"], ATTEMPT_ID).replace(f.digest, other_digest))
    report = saved / "report"
    old_report = (attempt / "report").read_text().replace(f"version={f.version}\n", f"version={old_version}\n")
    report.write_text(old_report)
    matches(older.run(), verdict="existing_installation", imp_version=f.version, health="unchecked",
            attempt_id=ATTEMPT_ID, attempt_resolved="no", o_verified="yes", o_health="ok",
            o_archive_sha256=other_digest, r_version=old_version)
    for bad_report in (None, old_report.replace("exit=0\n", "exit=1\n")):
        report.unlink(missing_ok=True)
        if bad_report is not None:
            report.write_text(bad_report)
        probe = older.run()
        matches(probe, attempt_id=ATTEMPT_ID, attempt_state="unresolved", verdict="needs_recovery")
        assert "o_attempt" not in probe and "r_version" not in probe

    # Perform the operator cleanup under the fixture's unit manager; retain provisioning history.
    units = ("imp-relay.service", "imp-feed.service")
    for action in ("stop", "disable"):
        subprocess.run(["systemctl", "--user", action, *units], env=s.env, check=True, timeout=GUARD)
    for path in (".local/share/imp", ".local/state/imp", ".local/bin", ".config/imp", ".config/systemd/user"):
        shutil.rmtree(s.home / path)
    backup, = s.home.glob(".tfrc.imp-backup.*")
    s.startup.write_bytes(backup.read_bytes())
    s.no_install()
    before = snapshot(s.home, mtime=True)
    matches(s.run(), imp="absent", relay="inactive", feed="inactive", health="unchecked",
            verdict="eligible", attempt_resolved="no", **evidence)
    assert snapshot(s.home, mtime=True) == before
    retained = snapshot(attempt, mtime=True)
    s.attempt(s.run("install"), "installed")
    assert snapshot(attempt, mtime=True) == retained

    s = f.site("history-unrelated-lock")
    saved = s.saved()
    (saved / "phase").write_text("install\n")
    s.lock.parent.mkdir(parents=True)
    s.lock.touch(mode=0o600)
    before = snapshot(s.home, mtime=True)
    with s.lock.open("rb") as handle:
        fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
        matches(s.run(), lock="held", verdict="install_in_progress", attempt_id=ATTEMPT_ID,
                attempt_state="unresolved", attempt_phase="install", attempt_resolved="no")
    matches(s.run(), lock="free", verdict="needs_recovery", attempt_id=ATTEMPT_ID,
            attempt_state="unresolved", attempt_resolved="no")
    assert snapshot(s.home, mtime=True) == before
    resolved = saved / "resolved"
    resolved.symlink_to(s.startup)
    matches(s.run(), verdict="needs_recovery", attempt_resolved="no")
    resolved.unlink()
    resolved.touch(mode=0o600)
    matches(s.run(), verdict="eligible", attempt_state="unresolved", attempt_resolved="yes")


CASES = {case.__name__: case for case in (
    fresh, refusals, direct_observation, paths, capture, acquisition, races, rollbacks, verification, interrupted,
    fact_coherence, corrupt_records, history,
)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--case", choices=CASES, action="append", help="run only the named case group (repeatable)")
    args = parser.parse_args()
    if os.getuid() == 0:
        parser.error("run as a normal user on supported Linux")
    os.umask(0o022)
    with tempfile.TemporaryDirectory(prefix="imp-s-", dir="/tmp") as directory:
        fixture = Fixture(Path(directory), args.archive.resolve())
        for name in args.case or CASES:
            CASES[name](fixture)
            print(f"server provisioning {name}: PASS", flush=True)


if __name__ == "__main__":
    main()
