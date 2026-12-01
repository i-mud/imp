#!/usr/bin/env python3
"""Native fresh-only acceptance: the shipped server bundle against a real systemd user manager.

Usage: test-native-fresh-only.py ARCHIVE [IMAGE]   (IMAGE: ubuntu:24.04 or debian:12; default ubuntu:24.04)

Boots IMAGE under systemd in a disposable privileged, network-isolated Docker container,
creates a fresh non-root account with a synthetic TinyFugue startup file and runs
`install.sh --fresh-only` from the extracted archive. No systemctl, PATH, OS or installer
fixture is used; the only fixture is the startup file. Needs Docker and a host that allows a
privileged container. This is not live TinyFugue gameplay acceptance.
"""

import shutil
import subprocess
import sys
import tempfile
import uuid
from pathlib import Path

DOCKERFILE = """FROM {image}
RUN apt-get update -qq && apt-get install -y --no-install-recommends systemd systemd-sysv \
libpam-systemd dbus-user-session curl ca-certificates strace && rm -rf /var/lib/apt/lists/* \
&& useradd --create-home impaccept && chmod 700 /home/impaccept \
&& systemctl mask systemd-binfmt.service proc-sys-fs-binfmt_misc.automount proc-sys-fs-binfmt_misc.mount
STOPSIGNAL SIGRTMIN+3
CMD ["/sbin/init"]
"""

ACCEPTANCE = r"""
set -euo pipefail
cd /opt/candidate/imp-server-*/
export HOME=/home/impaccept
. ./host-readiness.sh
for unit in imp-relay.service imp-feed.service imp-gateway.service; do
  systemctl --user show "$unit" --property=LoadState,ActiveState,UnitFileState
  test "$(imp_fresh_unit_state "$unit")" = absent
done
printf '/echo native-acceptance\n' > "$HOME/test.tfrc"; cp "$HOME/test.tfrc" "$HOME/original.tfrc"
test "$(imp_observed_verdict)" = eligible; echo observed=eligible
test ! -e "$IMP_INSTALL_LOCK"; mkdir -p -m 700 "${IMP_INSTALL_LOCK%/*}"
(umask 077; exec 8<>"$IMP_INSTALL_LOCK"; test "$(imp_fresh_verdict_locked 8)" = eligible); echo locked=eligible
strace -f -qq -s 4096 -e trace=execve,execveat -o "$HOME/exec.trace" \
  ./install.sh --fresh-only --connection ssh --tf-startup "$HOME/test.tfrc" --report "$HOME/install.report"
printf '/load ~/.config/imp/capture.tf\n' | cat - "$HOME/original.tfrc" | cmp - "$HOME/test.tfrc"
backup=$(ls "$HOME"/test.tfrc.imp-backup.*); cmp "$backup" "$HOME/original.tfrc"
for unit in imp-relay.service imp-feed.service; do
  systemctl --user is-enabled "$unit"; systemctl --user is-active "$unit"
  test "$(readlink -f "$HOME/.config/systemd/user/default.target.wants/$unit")" = "$HOME/.config/systemd/user/$unit"
done
# Enablement links exist only under the validated default.target.wants directory.
test "$(find "$HOME" -type l -name 'imp-*.service' | sort)" = "$(printf '%s\n' \
  "$HOME/.config/systemd/user/default.target.wants/imp-feed.service" \
  "$HOME/.config/systemd/user/default.target.wants/imp-relay.service")"
curl --noproxy '*' -fsS http://127.0.0.1:8787/healthz >/dev/null; echo relay_health=ok
test "$(wc -l < "$HOME/install.report")" = 15; test -z "$(ls "$HOME"/install.report.* 2>/dev/null || true)"
cat "$HOME/install.report"
for field in format=1 mode=fresh_only transaction=completed exit=0 mutation=started rollback=not_needed \
  startup=modified hook=inserted hook_bom=0 hook_legacy=0 hook_multiple=0 services=active; do
  grep -qx "$field" "$HOME/install.report"
done
grep -Eq '^linger=(yes|no|unknown)$' "$HOME/install.report"; grep -Eq '^version=[0-9]+\.[0-9]+\.[0-9]+' "$HOME/install.report"
# relay_health records the installer's own two-second probe, which can run before the relay listens; the curl above is the check that it does answer.
grep -Eq '^relay_health=(answered|unavailable)$' "$HOME/install.report"
sync -- "$HOME/install.report" "$HOME"
rc=0; ./install.sh --fresh-only --connection ssh --tf-startup "$HOME/test.tfrc" --report "$HOME/refused.report" || rc=$?
test "$rc" = 3; grep -qx mutation=none "$HOME/refused.report"; grep -qx transaction=not_completed "$HOME/refused.report"
test ! -e "$HOME/.config/imp/gateway.env"; test ! -e /etc/imp
test ! -e "$HOME/.config/systemd/user/default.target.wants/imp-gateway.service"
if grep -E 'execve(at)?\([^\[]*"([^"]*/)?(sudo|su|doas|pkexec|run0|imp-direct-edge)"|"direct-edge"' "$HOME/exec.trace"; then exit 1; fi
echo "native fresh-only: PASS ($(grep -c execve "$HOME/exec.trace") traced exec calls)"
"""


def run(*argv, **kwargs):
    return subprocess.run(argv, check=True, text=True, **kwargs)


def main():
    if len(sys.argv) not in (2, 3):
        sys.exit(__doc__)
    archive = Path(sys.argv[1]).resolve()
    image = sys.argv[2] if len(sys.argv) == 3 else "ubuntu:24.04"
    name = f"imp-native-{uuid.uuid4().hex[:8]}"
    with tempfile.TemporaryDirectory(prefix="imp-native-") as work:
        work = Path(work)
        (work / "Dockerfile").write_text(DOCKERFILE.format(image=image))
        tag = f"{name}:test"
        run("docker", "build", "-q", "-t", tag, str(work), stdout=subprocess.DEVNULL)
        try:
            run("docker", "run", "-d", "--name", name, "--network", "none", "--privileged",
                "--cgroupns=private", "--tmpfs", "/run", "--tmpfs", "/run/lock", tag, stdout=subprocess.DEVNULL)
            sidecar = Path(f"{archive}.sha256")
            run("docker", "exec", name, "mkdir", "-p", "/opt/candidate")
            for path in (archive, sidecar):
                if path.exists():
                    run("docker", "cp", str(path), f"{name}:/opt/candidate/")
            setup = (
                "systemctl is-system-running --wait >/dev/null || [ \"$(systemctl is-system-running)\" = degraded ];"
                "cd /opt/candidate; [ ! -f *.sha256 ] || sha256sum -c *.sha256; tar -xzf *.tar.gz;"
                "systemctl start user@$(id -u impaccept).service; . /etc/os-release; echo \"$PRETTY_NAME\"; "
                "systemctl --version | head -1; sha256sum *.tar.gz"
            )
            run("docker", "exec", name, "bash", "-ec", setup)
            uid = subprocess.run(["docker", "exec", name, "id", "-u", "impaccept"], check=True,
                                 capture_output=True, text=True).stdout.strip()
            run("docker", "exec", "-i", "--user", "impaccept", "-e", f"XDG_RUNTIME_DIR=/run/user/{uid}",
                "-e", f"DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/{uid}/bus", name, "bash", "-s",
                input=ACCEPTANCE)
        finally:
            subprocess.run(["docker", "rm", "-f", name], capture_output=True)
            subprocess.run(["docker", "image", "rm", tag], capture_output=True)


if __name__ == "__main__":
    main()
