#!/usr/bin/env python3
"""Run the documented acquisition block against local release fixtures."""

import hashlib
import os
from pathlib import Path
import pty
import re
import select
import shutil
import subprocess
import tarfile
from tempfile import TemporaryDirectory
import time
import unittest

ROOT = Path(__file__).resolve().parents[1]
DOC = ROOT / "docs/quickstart/tinyfugue-remote.md"
TAG = "v0.11.0"
BUNDLE = "imp-server-0.11.0"
ARCHIVE = f"{BUNDLE}-linux-x86_64.tar.gz"
SUMS = f"{ARCHIVE}.sha256"


def executable(path, text):
    path.write_text(text, encoding="utf-8")
    path.chmod(0o755)


def expect(terminal, prompt):
    deadline = time.monotonic() + 10
    received = b""
    while prompt not in received:
        ready, _, _ = select.select([terminal], [], [], max(0, deadline - time.monotonic()))
        if not ready:
            raise AssertionError(f"Prompt {prompt!r} not received: {received!r}")
        try:
            received += os.read(terminal.fileno(), 4096)
        except OSError as exc:
            raise AssertionError(f"Terminal closed before {prompt!r}: {received!r}") from exc


class AcquisitionTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        block, = re.findall(r"^```bash\n(.*?)^```$", DOC.read_text(encoding="utf-8"), re.M | re.S)
        cls.command = ["bash", "-c", block]

    def setUp(self):
        tmp = Path(self.enterContext(TemporaryDirectory()))
        self.home = tmp / "start here"
        self.home.mkdir()
        fixtures = tmp / "assets"
        fixtures.mkdir()
        self.archive = fixtures / ARCHIVE
        self.sums = fixtures / SUMS
        installer = tmp / "install.sh"
        executable(installer, """#!/usr/bin/env bash
set -eu
if [[ ${FAIL_INSTALL:-0} == 1 ]]; then exit 42; fi
[[ -t 0 && -t 1 && -t 2 ]]
[[ $(stat -c %a ..) == 700 ]]
IFS= read -r -p 'Fixture connection: ' choice
printf 'installer:%s:%s\\n' "${PWD##*/}" "$choice" >> "$TRACE"
""")
        with tarfile.open(self.archive, "w:gz") as tar:
            tar.add(installer, arcname=f"{BUNDLE}/install.sh")
        self.record = f"{hashlib.sha256(self.archive.read_bytes()).hexdigest()}  {ARCHIVE}\n".encode()
        self.sums.write_bytes(self.record)

        self.trace = tmp / "trace"
        bin_dir = tmp / "bin"
        bin_dir.mkdir()
        executable(bin_dir / "curl", f"""#!/usr/bin/env bash
set -eu
[[ $# == 12 && "${{*:1:10}}" == '-q --fail --silent --show-error --location --proto =https --proto-redir =https --output' ]]
asset=${{11}}
[[ $asset == {ARCHIVE} || $asset == {SUMS} ]]
[[ ${{12}} == "https://github.com/i-mud/imp/releases/download/{TAG}/$asset" ]]
printf '%s\\n' "$asset" >> "$TRACE"
exec "$REAL_CURL" -q --proto '=file' --silent --show-error --output "$asset" "$FIXTURES/$asset"
""")
        executable(bin_dir / "tar", """#!/usr/bin/env bash
set -eu
printf 'tar\\n' >> "$TRACE"
exec "$REAL_TAR" "$@"
""")
        self.env = {
            "PATH": f"{bin_dir}:{os.environ['PATH']}",
            "HOME": str(self.home),
            "LC_ALL": "C",
            "TRACE": str(self.trace),
            "FIXTURES": fixtures.as_uri(),
            "REAL_CURL": shutil.which("curl"),
            "REAL_TAR": shutil.which("tar"),
        }
        self.collision = self.home / BUNDLE
        self.collision.mkdir()
        self.canary = '#!/usr/bin/env bash\nprintf "wrong installer\\n" >> "$TRACE"\nexit 1\n'
        executable(self.collision / "install.sh", self.canary)
        self.cdpath = tmp / "other location"
        (self.cdpath / BUNDLE).mkdir(parents=True)
        self.other_installer = self.cdpath / BUNDLE / "install.sh"
        executable(self.other_installer, self.canary)
        for name in (ARCHIVE, SUMS, ".imp-server.keep"):
            (self.home / name).write_text(name, encoding="utf-8")

    def assert_trace(self, expected):
        self.assertEqual(self.trace.read_text(encoding="utf-8").splitlines(), expected)
        self.assertEqual({path.name for path in self.home.iterdir()}, {BUNDLE, ARCHIVE, SUMS, ".imp-server.keep"})
        self.assertEqual((self.collision / "install.sh").read_text(encoding="utf-8"), self.canary)
        self.assertEqual(self.other_installer.read_text(encoding="utf-8"), self.canary)
        for name in (ARCHIVE, SUMS, ".imp-server.keep"):
            self.assertEqual((self.home / name).read_text(encoding="utf-8"), name)

    def assert_failure(self, tag, expected, error):
        self.trace.write_text("", encoding="utf-8")
        result = subprocess.run(self.command, cwd=self.home, env=self.env, input=f"{tag}\n",
                                text=True, capture_output=True, timeout=10)
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn(error, result.stderr)
        self.assert_trace(expected)

    def test_verified_archive_in_installer_terminal(self):
        for command, env in (
            (self.command, {**self.env, "CDPATH": str(self.cdpath)}),
            (["bash", "-c", 'CDPATH=$1\n' + self.command[2], "bash", str(self.cdpath)], self.env),
        ):
            with self.subTest(inherited="CDPATH" in env):
                self.trace.write_text("", encoding="utf-8")
                self.check_installer_terminal(command, env)

    def check_installer_terminal(self, command, env):
        master, slave = pty.openpty()
        with os.fdopen(master, "rb", buffering=0) as terminal:
            with os.fdopen(slave, "rb", buffering=0) as tty:
                process = subprocess.Popen(command, cwd=self.home, env=env,
                                           stdin=tty, stdout=tty, stderr=tty)
            try:
                expect(terminal, b"Enter the matching official release tag (vX.Y.Z): ")
                os.write(master, f"{TAG}\n".encode())
                expect(terminal, b"Fixture connection: ")
                os.write(master, b"1\n")
                self.assertEqual(process.wait(timeout=10), 0)
            finally:
                if process.returncode is None:
                    process.kill()
                    process.wait()
        self.assert_trace([ARCHIVE, SUMS, "tar", f"installer:{BUNDLE}:1"])

    def test_failed_install_keeps_verified_bundle_for_recovery(self):
        result = subprocess.run(
            self.command, cwd=self.home, env={**self.env, "FAIL_INSTALL": "1", "CDPATH": str(self.cdpath)},
            input=f"{TAG}\n", text=True, capture_output=True, timeout=10,
        )
        self.assertEqual(result.returncode, 42)
        retained, = set(self.home.glob(".imp-server.*")) - {self.home / ".imp-server.keep"}
        self.assertIn(f"Verified bundle retained at {retained / BUNDLE} for recovery.", result.stderr)
        self.assertTrue((retained / BUNDLE / "install.sh").is_file())
        self.assertEqual((retained / ARCHIVE).read_bytes(), self.archive.read_bytes())
        self.assertEqual(self.trace.read_text(encoding="utf-8").splitlines(), [ARCHIVE, SUMS, "tar"])
        self.assertEqual(self.other_installer.read_text(encoding="utf-8"), self.canary)

    def test_rejects_nonrelease_tags(self):
        for tag in ("", "latest", "0.11.0", "v0.11.0-rc.1", "v00.11.0", " v0.11.0", "v0.11.0/../other"):
            with self.subTest(tag=tag):
                self.assert_failure(tag, [], "Enter an official release tag")

    def test_requires_both_downloads(self):
        for asset, expected in ((self.archive, [ARCHIVE]), (self.sums, [ARCHIVE, SUMS])):
            with self.subTest(asset=asset.name):
                content = asset.read_bytes()
                asset.unlink()
                self.assert_failure(TAG, expected, "curl:")
                asset.write_bytes(content)

    def test_requires_one_exact_checksum_record(self):
        other = self.record.replace(ARCHIVE.encode(), b"other.tar.gz")
        records = {
            "empty": b"",
            "malformed digest": b"x" + self.record[1:],
            "wrong filename": other,
            "extra record": self.record + other,
            "duplicate record": self.record * 2,
            "binary data": self.record + b"\0",
            "wrong digest": (b"0" if self.record[0:1] != b"0" else b"1") + self.record[1:],
        }
        for case, record in records.items():
            with self.subTest(case=case):
                self.sums.write_bytes(record)
                self.assert_failure(TAG, [ARCHIVE, SUMS], "Release checksum does not match")


if __name__ == "__main__":
    unittest.main(verbosity=2)
