#!/usr/bin/env python3
"""Exercise deploy/host-readiness.sh in isolated per-distribution containers.

Usage: test-host-readiness.py

Each Docker image supplies its real /etc/os-release, glibc, coreutils and util-linux;
nothing in the shipped script is overridden. Only user systemd and curl, which the
images lack, are PATH shims inside the container. Every case runs under dash and under
bash with set -euo pipefail, with real flock(2) locks on a real filesystem.
"""

import os
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
READINESS = ROOT / "deploy/host-readiness.sh"
# glibc: debian:12 2.36, ubuntu:24.04 2.39 (supported); debian:11 2.31, ubuntu:22.04 2.35 (not).
IMAGES = {"debian:12": True, "ubuntu:24.04": True, "debian:11": False, "ubuntu:22.04": False}

EVALUATION_TOOLS = "uname id stat ls flock readlink getconf systemctl".split()
INSTALL_TOOLS = (
    "bash curl sha256sum cmp tar gzip mktemp base64 setsid timeout df install dirname mkdir "
    "chmod cp cat ln mv rm rmdir sync tr date sleep"
).split()
SYSTEMCTL = """#!/bin/sh
[ "${1-}" = --user ] && shift
op=${1-}
for unit; do :; done
case $op in
  is-active | is-enabled) [ -e "$HOME/.units/$op-$unit" ] ;;
  show)
    if [ "$2" = --property=UnitPath ]; then
      path=${MANAGER_CONFIG:-$HOME/.config}/systemd
      run=/run/user/$(id -u)/systemd
      case ${UNIT_LAYOUT-} in
        stock) printf '%s\\n' "$path/user.control $run/user.control $run/transient $run/generator.early $path/user /etc/xdg/systemd/user /etc/systemd/user /run/systemd/user $HOME/.local/share/systemd/user /usr/lib/systemd/user" ;;
        stock_other_uid) printf '%s\\n' "$path/user.control /run/user/0/systemd/user.control $run/transient $run/generator.early $path/user /etc/systemd/user" ;;
        missing_config) printf '%s\\n' "$path/user.control $run/user.control $run/transient $run/generator.early /etc/xdg/systemd/user /etc/systemd/user" ;;
        reordered) printf '%s\\n' "$path/user $path/user.control $run/user.control $run/transient $run/generator.early /etc/systemd/user" ;;
        runtime_gap) printf '%s\\n' "$path/user.control $run/user.control $run/transient $path/user /etc/systemd/user" ;;
        override) printf '%s\\n' "/srv/units /etc/systemd/user" ;;
        empty) printf '\\n' ;;
        newline) printf '%s\\n' "$path/user.control $path/user" "$HOME/redirected" ;;
        relative) printf '%s\\n' "$path/user.control systemd/user" ;;
        failed) exit 1 ;;
        *) printf '%s\\n' "$path/user.control $path/user /etc/systemd/user" ;;
      esac
      exit
    fi
    case ${SHOW_RESPONSE-} in
      failed) exit 1 ;;
      empty) exit 0 ;;
    esac
    if [ "$unit" = --value ]; then
      echo not-found
      exit
    fi
    if [ -e "$HOME/.units/is-enabled-$2" ]; then
      printf '%s\\n' LoadState=loaded ActiveState=active UnitFileState=enabled
    else
      printf '%s\\n' ActiveState=inactive LoadState=not-found
      case ${SHOW_RESPONSE-} in
        malformed) echo UnitFileState=wrong ;;
        missing_key) ;;
        duplicate) printf '%s\\n' UnitFileState= LoadState=not-found ;;
        *) echo UnitFileState= ;;
      esac
    fi
    ;;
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

tool_path=$(mktemp -d)
for b in /shims /usr/local/sbin /usr/local/bin /usr/sbin /usr/bin /sbin /bin; do
  for f in "$b"/*; do
    n=${f##*/}; [ -e "$f" ] || continue
    [ -e "$tool_path/$n" ] || ln -s "$f" "$tool_path/$n"
  done
done
for tool in $IMP_EVALUATION_TOOLS $IMP_INSTALL_TOOLS; do
  fresh
  mv "$tool_path/$tool" "$tool_path/.removed"
  r "missing_$tool" "$(PATH=$tool_path imp_observed_verdict)"
  if [ "$tool" = systemctl ]; then
    PATH=$tool_path imp_footprint; r footprint_no_systemctl "$IMP_FOOTPRINT"
  fi
  mv "$tool_path/.removed" "$tool_path/$tool"
done
fresh
for response in failed empty malformed missing_key duplicate; do
  SHOW_RESPONSE=$response imp_footprint; r "footprint_show_$response" "$IMP_FOOTPRINT"
  r "verdict_show_$response" "$(SHOW_RESPONSE=$response imp_observed_verdict)"
done
SHOW_RESPONSE=empty imp_footprint standard
r standard_empty_show "$IMP_FOOTPRINT"
SHOW_RESPONSE=failed imp_footprint standard
r standard_failed_show "$IMP_FOOTPRINT"
r verdict_no_manager "$(NO_MANAGER=1 imp_observed_verdict)"
r verdict_alternate_client_config "$(XDG_CONFIG_HOME=$HOME/custom imp_observed_verdict)"
r verdict_alternate_manager_config "$(MANAGER_CONFIG=$HOME/custom imp_observed_verdict)"
for layout in stock stock_other_uid missing_config reordered runtime_gap override empty newline relative failed; do
  r "verdict_unitpath_$layout" "$(UNIT_LAYOUT=$layout imp_observed_verdict)"
done
r verdict_unitpath_client_override "$(UNIT_LAYOUT=stock SYSTEMD_UNIT_PATH=$HOME/units imp_observed_verdict)"
r verdict_unitpath_client_override_append "$(UNIT_LAYOUT=stock SYSTEMD_UNIT_PATH=$HOME/units: imp_observed_verdict)"
r verdict_unitpath_client_xdg_stock "$(UNIT_LAYOUT=stock XDG_CONFIG_HOME=$HOME/.config imp_observed_verdict)"
r verdict_unitpath_manager_redirect_stock "$(UNIT_LAYOUT=stock MANAGER_CONFIG=$HOME/custom imp_observed_verdict)"
for dest in .local/bin .local/share .local/state .config .config/systemd/user .config/systemd/user/default.target.wants; do
  fresh; mkdir -p "$HOME/$dest"; chmod 000 "$HOME/$dest"
  r "verdict_inaccessible_$dest" "$(imp_observed_verdict)"
  chmod 700 "$HOME/$dest"
  mv "$HOME/$dest" "$HOME/target"; ln -s "$HOME/target" "$HOME/$dest"
  r "verdict_linked_$dest" "$(imp_observed_verdict)"
done
fresh; mkdir -p "$HOME/.config/systemd/user/default.target.wants"
ln -s /no-such-unit "$HOME/.config/systemd/user/default.target.wants/imp-relay.service"
r verdict_existing_wants "$(imp_observed_verdict)"
imp_footprint standard; r standard_existing_wants "$IMP_FOOTPRINT"
fresh; mkdir -m 700 "$HOME/.imp-install-rollback.abcd"
r verdict_rollback_marker "$(imp_observed_verdict)"
imp_footprint; r footprint_rollback_marker "$IMP_FOOTPRINT"
fresh; mkdir -m 700 "$HOME/.imp-provision"; mkdir -m 755 "$HOME/.imp-provision/attempts"
r verdict_attempts_755 "$(imp_observed_verdict)"
fresh; mkdir -m 700 "$HOME/.imp-provision"; ln -s "$HOME" "$HOME/.imp-provision/incoming"
r verdict_incoming_link "$(imp_observed_verdict)"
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
p lock-standard "$L" std_lock_linked_ancestor
mkdir -p "$HOME/real/state"; p lock-standard "$L" std_lock_linked_parent
chmod 775 "$HOME/real"; p lock-standard "$L" std_lock_unsafe_target
chmod 700 "$HOME/real"; ln -s "$HOME/nowhere" "$L"; p lock-standard "$L" std_lock_linked_final
fresh; mkdir -p "$HOME/open/real/state"; chmod 777 "$HOME/open"
ln -s "$HOME/open/real" "$HOME/.local"; p lock-standard "$L" std_lock_unsafe_traversal
r observe_linked_ancestor "$(imp_observe_lock)"
fresh; mkdir -m 777 "$HOME/.local"; chmod 777 "$HOME/.local"; p lock "$L" lock_writable_ancestor
fresh; mkdir -m 700 "$HOME/reports"; p report "$HOME/reports/r" report_new
chmod 500 "$HOME/reports"; p report "$HOME/reports/r" report_unwritable_parent
chmod 700 "$HOME/reports"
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
    **{f"missing_{tool}": "missing_prerequisites" for tool in EVALUATION_TOOLS + INSTALL_TOOLS},
    "footprint_no_systemctl": "unknown",
    **{f"footprint_show_{case}": "unknown" for case in ("failed", "empty", "malformed", "missing_key", "duplicate")},
    **{f"verdict_show_{case}": "indeterminate" for case in ("failed", "empty", "malformed", "missing_key", "duplicate")},
    **{
        f"verdict_{case}_{dest}": "unsafe_paths"
        for case in ("inaccessible", "linked")
        for dest in (".local/bin", ".local/share", ".local/state", ".config", ".config/systemd/user",
                     ".config/systemd/user/default.target.wants")
    },
    "standard_empty_show": "absent",
    "standard_failed_show": "unknown",
    "verdict_no_manager": "missing_prerequisites",
    "verdict_alternate_client_config": "unsafe_paths",
    **{f"verdict_unitpath_{case}": "unsafe_paths" for case in (
        "stock_other_uid", "missing_config", "reordered", "runtime_gap", "override", "empty", "newline",
        "relative", "failed", "client_override", "client_override_append", "manager_redirect_stock")},
    "verdict_unitpath_stock": "eligible",
    "verdict_unitpath_client_xdg_stock": "eligible",
    "verdict_alternate_manager_config": "unsafe_paths",
    "verdict_existing_wants": "existing_installation",
    "standard_existing_wants": "absent",
    "verdict_rollback_marker": "needs_recovery",
    "footprint_rollback_marker": "absent",
    "verdict_attempts_755": "unsafe_paths",
    "verdict_incoming_link": "unsafe_paths",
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
    "std_lock_linked_ancestor": "ok",
    "std_lock_linked_parent": "ok",
    "std_lock_unsafe_target": "refused",
    "std_lock_unsafe_traversal": "refused",
    "std_lock_linked_final": "refused",
    "lock_writable_ancestor": "refused",
    "report_new": "ok",
    "report_unwritable_parent": "ok",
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
    "observed", "locked_free", "locked_again",
    *(f"missing_{tool}" for tool in INSTALL_TOOLS),
    *(k for k in SUPPORTED if k.startswith("verdict_")),
}
# The observer validates the lock ancestry even before assessing platform support.
PLATFORM_FIRST -= {"verdict_inaccessible_.local/state", "verdict_linked_.local/state"}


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


SECURITY = r"""
useradd -U -m -d /tmp/upg impupg
useradd -M -G impupg secondary
useradd -M -g impupg primary
chmod 755 /tmp/upg
mkdir -p /tmp/upg/.local/state
chmod 775 /tmp/upg/.local/state
chown -R impupg:impupg /tmp/upg/.local
for outsider in primary secondary; do
  setpriv --reuid="$outsider" --regid="$(id -g "$outsider")" --init-groups test -w /tmp/upg/.local/state
done
as_owner() {
  setpriv --reuid=impupg --regid=impupg --init-groups env HOME=/tmp/upg "$@"
}
as_owner "$1" -eu -c '
  . /imp/host-readiness.sh
  printf "group=%s\n" "$(imp_observed_verdict)"
  if imp_path_ok lock-standard "$IMP_INSTALL_LOCK"; then echo std_group=ok; else echo std_group=refused; fi
'
chmod 700 /tmp/upg/.local/state
mkdir -m 711 /etc/imp
as_owner "$1" -eu -c '. /imp/host-readiness.sh; printf "direct_absent=%s\n" "$(imp_observed_verdict)"'
ln -s /no-such-target /etc/imp/direct-edge.json
as_owner "$1" -eu -c '. /imp/host-readiness.sh; printf "direct_link=%s\n" "$(imp_observed_verdict)"'
chmod 700 /etc/imp
as_owner "$1" -eu -c '
  . /imp/host-readiness.sh
  printf "direct_unobservable=%s\n" "$(imp_observed_verdict)"
  imp_footprint standard; printf "standard_direct=%s\n" "$IMP_FOOTPRINT"
'
setpriv --reuid="$2" --regid="$3" --clear-groups env HOME=/acl "$1" -eu -c '
  . /imp/host-readiness.sh
  for kind in default access; do
    if imp_owner_mode_ok "$HOME/$kind"; then echo "$kind=ok"; else echo "$kind=refused"; fi
  done
  printf "default_lock=%s\n" "$(imp_observed_verdict)"
  if imp_path_ok lock-standard "$IMP_INSTALL_LOCK"; then echo std_acl=ok; else echo std_acl=refused; fi
'
"""

SECURITY_EXPECTED = {
    "group": "unsafe_paths", "std_group": "refused",
    "direct_absent": "eligible", "direct_link": "existing_installation",
    "direct_unobservable": "indeterminate", "standard_direct": "absent",
    "default": "refused", "access": "refused",
    "default_lock": "unsafe_paths", "std_acl": "refused",
}


def security_fixtures(image, shell, work):
    script = work / "security.sh"
    script.write_text(SECURITY)
    done = subprocess.run(
        ["docker", "run", "--rm", "--network", "none", "-v", f"{READINESS}:/imp/host-readiness.sh:ro",
         "-v", f"{script}:/imp/security.sh:ro", "-v", f"{work / 'acl'}:/acl",
         "-v", f"{work / 'shims'}:/shims:ro",
         "-e", "PATH=/shims:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin", image, "sh", "-eu",
         "/imp/security.sh", shell, str(os.getuid()), str(os.getgid())],
        capture_output=True, text=True, timeout=600,
    )
    if done.returncode:
        sys.exit(f"FAIL: {image} {shell} security fixtures: {done.stdout}{done.stderr}")
    return dict(line.split("=", 1) for line in done.stdout.splitlines())


def make_acl_fixtures(home):
    home.mkdir(mode=0o700)
    # Linux POSIX ACL xattr v2: owner, named user, owning group, mask, others.
    # Default ACLs do not change the directory's displayed octal mode.
    for path, kind, mask in (("default", "default", 7), ("access", "access", 4), (".local", "default", 7)):
        target = home / path
        target.mkdir(mode=0o700)
        acl = struct.pack("<I", 2) + b"".join(
            struct.pack("<HHI", tag, perm, uid) for tag, perm, uid in
            ((1, 7, 0xFFFFFFFF), (2, mask, os.getuid() + 1), (4, 0, 0xFFFFFFFF),
             (16, mask, 0xFFFFFFFF), (32, 0, 0xFFFFFFFF))
        )
        os.setxattr(target, f"system.posix_acl_{kind}", acl)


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
        make_acl_fixtures(work / "acl")
        for image in ("debian:12", "ubuntu:24.04"):
            for shell in ("dash", "bash"):
                security = security_fixtures(image, shell, work)
                if security != SECURITY_EXPECTED:
                    failures.append(f"{image} {shell} security fixtures: {security}")
                else:
                    print(f"{image} {shell}: group, ACL and external footprint cases PASS")
        if failures:
            sys.exit("FAIL:\n" + "\n".join(failures))
    print("host readiness: PASS")


if __name__ == "__main__":
    main()
