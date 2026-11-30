#!/usr/bin/env python3
"""Exercise deploy/host-readiness.sh in isolated per-distribution containers.

Usage: test-host-readiness.py

Each Docker image supplies its real /etc/os-release, glibc, coreutils and util-linux;
nothing in the shipped script is overridden. Only user systemd and curl, which the
images lack, are PATH shims inside the container. Every case runs under dash and under
bash with set -euo pipefail, with real flock(2) locks on a real filesystem.
"""

import os
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
READINESS = ROOT / "deploy/host-readiness.sh"
# glibc: debian:12 2.36, ubuntu:24.04 2.39 (supported); debian:11 2.31, ubuntu:22.04 2.35 (not).
IMAGES = {"debian:12": True, "ubuntu:24.04": True, "debian:11": False, "ubuntu:22.04": False}

SYSTEMCTL = """#!/bin/sh
[ "${1-}" = --user ] && shift
op=${1-}
for unit; do :; done
case $op in
  is-active | is-enabled) [ -e "$HOME/.units/$op-$unit" ] ;;
  show) [ -z "${SHOW_FAILS-}" ] || exit 1; echo not-found ;;
  show-environment) [ -z "${NO_MANAGER-}" ] ;;
  *) exit 1 ;;
esac
"""

# Prints NAME=RESULT lines; the harness compares them with the expectations below.
CASES = r"""
. /imp/host-readiness.sh
L=$IMP_INSTALL_LOCK
r() { printf '%s=%s\n' "$1" "$2"; }
p() { if imp_path_ok "$1" "$2"; then r "$3" ok; else r "$3" refused; fi; }
fresh() { rm -rf "$HOME"; mkdir -m 755 "$HOME"; }
without() {
  d=$(mktemp -d); for b in /shims /usr/local/sbin /usr/local/bin /usr/sbin /usr/bin /sbin /bin; do
    for f in "$b"/*; do n=${f##*/}; [ -e "$f" ] || continue; [ "$n" = "$1" ] || [ -e "$d/$n" ] || [ -L "$d/$n" ] || ln -s "$f" "$d/$n"; done
  done; printf '%s' "$d"
}

fresh
r observed "$(imp_observed_verdict)"
r observe_absent "$(imp_observe_lock)"
if [ -e "$L" ] || [ -e "$HOME/.local" ]; then r observer_created yes; else r observer_created no; fi
mkdir -p "$HOME/.local/state"
r locked_unopened "$(imp_fresh_verdict_locked 8)"
exec 8<>"$HOME/other"
r locked_other_file "$(imp_fresh_verdict_locked 8)"
exec 8<>"$L"
r locked_free "$(imp_fresh_verdict_locked 8)"
if flock -n "$L" true; then r separate_while_held free; else r separate_while_held conflict; fi
r observe_held "$(imp_observe_lock)"
r observed_held "$(imp_observed_verdict)"
r locked_again "$(imp_fresh_verdict_locked 8)"
exec 8>&-
if flock -n "$L" true; then r after_close free; else r after_close conflict; fi
exec 7<>"$L"; flock -n 7
exec 8<>"$L"
r locked_contended "$(imp_fresh_verdict_locked 8)"
exec 7>&- 8>&-

for tool in $IMP_EVALUATION_TOOLS curl setsid sync; do
  fresh; d=$(without "$tool")
  r "missing_$tool" "$(PATH=$d imp_observed_verdict)"
done
fresh; d=$(without systemctl); PATH=$d imp_footprint; r footprint_no_systemctl "$IMP_FOOTPRINT"
fresh; SHOW_FAILS=1 imp_footprint; r footprint_show_fails "$IMP_FOOTPRINT"
fresh; r verdict_show_fails "$(SHOW_FAILS=1 imp_observed_verdict)"
fresh; r verdict_no_manager "$(NO_MANAGER=1 imp_observed_verdict)"
fresh; mkdir -p "$HOME/.config/imp"; r verdict_existing "$(imp_observed_verdict)"
fresh; mkdir -p "$HOME/.units"; : > "$HOME/.units/is-enabled-imp-gateway.service"
r verdict_gateway "$(imp_observed_verdict)"
fresh; mkdir -p "$HOME/.local/share/imp/.install-backup.1"; r verdict_recovery "$(imp_observed_verdict)"

fresh; mkdir -m 700 "$HOME/.imp-provision"; p workdir "$HOME/.imp-provision" workdir_700
chmod 755 "$HOME/.imp-provision"; p workdir "$HOME/.imp-provision" workdir_755
r verdict_workdir_755 "$(imp_observed_verdict)"
fresh; mkdir -m 700 "$HOME/real"; ln -s real "$HOME/.imp-provision"; p workdir "$HOME/.imp-provision" workdir_link
r verdict_workdir_link "$(imp_observed_verdict)"
fresh; p lock "$L" lock_absent_parents
mkdir -p "$HOME/.local/state"; : > "$L"; p lock "$L" lock_file
rm "$L"; ln -s "$HOME/target" "$L"; p lock "$L" lock_link
fresh; mkdir "$HOME/real"; ln -s real "$HOME/.local"; p lock "$L" lock_linked_ancestor
r observe_linked_ancestor "$(imp_observe_lock)"
fresh; mkdir -m 777 "$HOME/.local"; chmod 777 "$HOME/.local"; p lock "$L" lock_writable_ancestor
fresh; mkdir -m 700 "$HOME/reports"; p report "$HOME/reports/r" report_new
: > "$HOME/reports/r"; p report "$HOME/reports/r" report_exists
p report "$HOME/missing/r" report_missing_parent
mkdir -m 700 "$HOME/real"; ln -s real "$HOME/linked"; p report "$HOME/linked/r" report_linked_parent
p report reports/r report_relative
p report "$HOME/reports/../reports/x" report_dotdot
fresh; printf '/echo\n' > "$HOME/.tfrc"; p startup "$HOME/.tfrc" startup_file
ln -s .tfrc "$HOME/link.tf"; p startup "$HOME/link.tf" startup_link
mkdir "$HOME/real"; printf '/echo\n' > "$HOME/real/s.tf"; ln -s real "$HOME/dir"
p startup "$HOME/dir/s.tf" startup_linked_parent
mkdir -m 777 "$HOME/open"; chmod 777 "$HOME/open"; printf '/echo\n' > "$HOME/open/s.tf"
p startup "$HOME/open/s.tf" startup_writable_parent
mkdir -m 700 "$HOME/srv"; printf '/echo\n' > "$HOME/srv/s.tf"; p startup "$HOME/srv/s.tf" startup_nested
p startup /etc/hostname startup_foreign_owner
fresh; mkdir -m 700 "$HOME/in"; : > "$HOME/in/a"; p preseed "$HOME/in/a" preseed_file
ln -s a "$HOME/in/b"; p preseed "$HOME/in/b" preseed_link
"""

SUPPORTED = {
    "observed": "eligible",
    "observe_absent": "absent",
    "observer_created": "no",
    "locked_unopened": "lock_not_held",
    "locked_other_file": "lock_not_held",
    "locked_free": "eligible",
    "separate_while_held": "conflict",
    "observe_held": "held",
    "observed_held": "install_in_progress",
    "locked_again": "eligible",
    "after_close": "free",
    "locked_contended": "lock_not_held",
    **{
        f"missing_{tool}": "missing_prerequisites"
        for tool in ("uname", "id", "stat", "flock", "readlink", "getconf", "systemctl", "curl", "setsid", "sync")
    },
    "footprint_no_systemctl": "unknown",
    "footprint_show_fails": "unknown",
    "verdict_show_fails": "indeterminate",
    "verdict_no_manager": "missing_prerequisites",
    "verdict_existing": "existing_installation",
    "verdict_gateway": "existing_installation",
    "verdict_recovery": "needs_recovery",
    "workdir_700": "ok",
    "workdir_755": "refused",
    "verdict_workdir_755": "unsafe_paths",
    "workdir_link": "refused",
    "verdict_workdir_link": "unsafe_paths",
    "lock_absent_parents": "ok",
    "lock_file": "ok",
    "lock_link": "refused",
    "lock_linked_ancestor": "refused",
    "observe_linked_ancestor": "unsafe",
    "lock_writable_ancestor": "refused",
    "report_new": "ok",
    "report_exists": "refused",
    "report_missing_parent": "refused",
    "report_linked_parent": "refused",
    "report_relative": "refused",
    "report_dotdot": "refused",
    "startup_file": "ok",
    "startup_link": "refused",
    "startup_linked_parent": "refused",
    "startup_writable_parent": "refused",
    "startup_nested": "ok",
    "startup_foreign_owner": "refused",
    "preseed_file": "ok",
    "preseed_link": "refused",
}
# Platform is checked before anything that depends on the host's state.
PLATFORM_FIRST = {
    "observed",
    "locked_free",
    "locked_again",
    "observed_held",
    "verdict_show_fails",
    "verdict_no_manager",
    "verdict_existing",
    "verdict_gateway",
    "verdict_recovery",
    "verdict_workdir_755",
    "verdict_workdir_link",
    *(k for k in SUPPORTED if k.startswith("missing_") and k not in (
        "missing_uname", "missing_id", "missing_stat", "missing_flock", "missing_readlink", "missing_getconf",
        "missing_systemctl")),
}


def expected(supported):
    out = dict(SUPPORTED)
    if not supported:
        for key in PLATFORM_FIRST:
            if out[key] != "install_in_progress":
                out[key] = "unsupported_platform"
    return out


def run(image, shell, work, *, user=True):
    script = work / "cases.sh"
    script.write_text(("set -euo pipefail\n" if shell == "bash" else "set -eu\n") + CASES)
    command = [
        "docker", "run", "--rm", "--network", "none",
        "-v", f"{READINESS}:/imp/host-readiness.sh:ro",
        "-v", f"{work / 'shims'}:/shims:ro",
        "-v", f"{script}:/imp/cases.sh:ro",
        "-e", "HOME=/tmp/home", "-e", "PATH=/shims:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
    ]
    if user:
        command += ["--user", "4242:4242"]
    command += [image, shell, "/imp/cases.sh"]
    done = subprocess.run(command, capture_output=True, text=True, timeout=600)
    if done.returncode != 0:
        sys.exit(f"FAIL: {image} {shell}: case script exited {done.returncode}\n{done.stdout}{done.stderr}")
    return dict(line.split("=", 1) for line in done.stdout.splitlines())


UPG = r"""
useradd -U -m -d /tmp/upg impupg
chmod 750 /tmp/upg
mkdir /tmp/upg/private /tmp/upg/shared
chmod 775 /tmp/upg/private /tmp/upg/shared
chown impupg:impupg /tmp/upg/private
chown impupg:users /tmp/upg/shared
exec setpriv --reuid=impupg --regid=impupg --init-groups env HOME=/tmp/upg sh -c '
  . /imp/host-readiness.sh
  for d in private shared; do
    if imp_owner_mode_ok "/tmp/upg/$d"; then echo "$d=ok"; else echo "$d=refused"; fi
  done'
"""


def private_group(image, work):
    """Group write is accepted only for the user's own private group (umask 002 layouts)."""
    script = work / "upg.sh"
    script.write_text(UPG)
    done = subprocess.run(
        ["docker", "run", "--rm", "--network", "none", "-v", f"{READINESS}:/imp/host-readiness.sh:ro",
         "-v", f"{script}:/imp/upg.sh:ro", image, "sh", "-eu", "/imp/upg.sh"],
        capture_output=True, text=True, timeout=600,
    )
    return dict(line.split("=", 1) for line in done.stdout.splitlines() if "=" in line) | {
        "rc": str(done.returncode)
    }


def main():
    if os.getuid() == 0:
        sys.exit("run as a normal user")
    with tempfile.TemporaryDirectory(prefix="imp-readiness-") as directory:
        work = Path(directory)
        (work / "shims").mkdir()
        for name, text in (("systemctl", SYSTEMCTL), ("curl", "#!/bin/sh\nexit 0\n")):
            (work / "shims" / name).write_text(text)
            (work / "shims" / name).chmod(0o755)
        work.chmod(0o755)
        failures = []
        for image, supported in IMAGES.items():
            for shell in ("dash", "bash"):
                actual = run(image, shell, work)
                want = expected(supported)
                diff = {k: (want.get(k), actual.get(k)) for k in sorted(set(want) | set(actual))
                        if want.get(k) != actual.get(k)}
                if diff:
                    failures.append(f"{image} {shell}: {diff}")
                else:
                    print(f"{image} {shell}: {len(want)} cases PASS")
        # uid 0 is refused before anything else is evaluated.
        root = run("debian:12", "dash", work, user=False)
        if root.get("observed") != "unsupported_account":
            failures.append(f"root account: {root.get('observed')}")
        else:
            print("debian:12 root: unsupported_account PASS")
        for image in ("debian:12", "ubuntu:24.04"):
            groups = private_group(image, work)
            if groups != {"private": "ok", "shared": "refused", "rc": "0"}:
                failures.append(f"{image} group write: {groups}")
            else:
                print(f"{image} group write: private group accepted, shared group refused PASS")
        if failures:
            sys.exit("FAIL:\n" + "\n".join(failures))
    print("host readiness: PASS")


if __name__ == "__main__":
    main()
