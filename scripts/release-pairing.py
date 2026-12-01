#!/usr/bin/env python3
"""Bind and verify the server archive and Windows installer from one workflow run."""

import argparse
import hashlib
import io
import json
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
VERSION = r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)"
POSITIVE = r"[1-9][0-9]*"
SHA256 = r"[0-9a-f]{64}"
MARKER = b"IMP-SERVER-BINDING/1 "
DESKTOP_NAMES = {"imp.exe", "imp-desktop.exe"}
SOURCES = {"release": "release", "candidate": "preseeded"}
FIELDS = (
    ("VERSION", "desktopVersion", "version"),
    ("ARCHIVE", "serverArchive", "archive"),
    ("ARCHIVE_SHA256", "serverArchiveSha256", "sha256"),
    ("ARCHIVE_BYTES", "serverArchiveBytes", "bytes"),
    ("EXTRACTED_BYTES", "serverExtractedBytes", "extracted"),
    ("SOURCE", "serverSource", "source"),
)


def require(condition, message):
    if not condition:
        raise ValueError(message)


def unique_object(items):
    obj = dict(items)
    require(len(obj) == len(items), "duplicate JSON key")
    return obj


def read_json(path):
    return json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique_object)


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def release_tag(tag):
    require(
        tag is not None and re.fullmatch("v" + VERSION, tag),
        "a vX.Y.Z release tag is required",
    )


def server_binding(directory, mode, tag, version):
    require(
        isinstance(version, str) and re.fullmatch(VERSION, version),
        "invalid package.json version",
    )
    if mode == "release":
        release_tag(tag)
        require(tag == f"v{version}", "release tag does not match package.json version")
    else:
        require(tag is None, "candidate mode must not have a tag")

    manifest = directory / "server-archive.env"
    lines = manifest.read_bytes().decode("ascii").split("\n")
    expected_keys = {f"IMP_SERVER_{key}" for key, _, _ in FIELDS[:-1]}
    require(
        len(lines) == len(expected_keys) + 1 and lines[-1] == "",
        "invalid server manifest format",
    )
    pairs = [line.partition("=") for line in lines[:-1]]
    require(
        all(sep for _, sep, _ in pairs)
        and {key for key, _, _ in pairs} == expected_keys,
        "invalid server manifest fields",
    )
    values = {key: value for key, _, value in pairs}
    version_m, archive_m, digest_m, bytes_m, extracted_m = (
        values[f"IMP_SERVER_{key}"] for key, _, _ in FIELDS[:-1]
    )
    archive_name = f"imp-server-{version}-linux-x86_64.tar.gz"
    require(
        version_m == version and archive_m == archive_name,
        "server manifest version or archive name mismatch",
    )
    require(re.fullmatch(SHA256, digest_m), "invalid server manifest SHA-256")
    for count in (bytes_m, extracted_m):
        require(
            len(count) <= 20 and re.fullmatch(POSITIVE, count) and int(count) < 2**64,
            "invalid server manifest byte count",
        )

    archive = directory / archive_name
    require(
        archive.stat().st_size == int(bytes_m), "server archive byte count mismatch"
    )
    require(sha256(archive) == digest_m, "server archive SHA-256 mismatch")
    require(
        (directory / f"{archive_name}.sha256").read_bytes()
        == f"{digest_m}  {archive_name}\n".encode("ascii"),
        "server archive sidecar mismatch",
    )

    tar_version = f"imp-server-{version}/VERSION"
    expected_version = f"{version}\n".encode("ascii")
    versions = 0
    extracted = 0
    with tarfile.open(archive, "r|gz") as tar:
        for member in tar:
            if not member.islnk():
                extracted += member.size
            if member.name == tar_version:
                versions += 1
                require(
                    member.isfile() and member.size == len(expected_version),
                    "invalid server archive VERSION",
                )
                with tar.extractfile(member) as stream:
                    require(
                        stream.read() == expected_version,
                        "server archive VERSION mismatch",
                    )
    require(versions == 1, "server archive must contain exactly one VERSION")
    require(extracted == int(extracted_m), "server extracted byte count mismatch")

    return {
        "desktopVersion": version,
        "serverArchive": archive_name,
        "serverArchiveSha256": digest_m,
        "serverArchiveBytes": int(bytes_m),
        "serverExtractedBytes": extracted,
        "serverSource": SOURCES[mode],
    }


def binding_marker(binding):
    fields = " ".join(f"{field}={binding[key]}" for _, key, field in FIELDS)
    return MARKER + f"{fields} end".encode("ascii")


def desktop_payload(directory):
    matches = [
        p
        for p in directory.rglob("*")
        if p.name.lower() in DESKTOP_NAMES and p.is_file()
    ]
    require(
        len(matches) == 1 and not matches[0].is_symlink(),
        "NSIS must contain exactly one Imp.exe or imp-desktop.exe payload",
    )
    return matches[0].read_bytes()


def extract_desktop(installer):
    seven_zip = shutil.which("7z") or shutil.which("7zz")
    if not seven_zip and os.name == "nt":
        for var in ("ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"):
            if root := os.environ.get(var):
                candidate = Path(root) / "7-Zip" / "7z.exe"
                if candidate.is_file():
                    seven_zip = candidate
                    break
    require(
        seven_zip,
        "7-Zip (7z or 7zz with NSIS support) is required to inspect the installer",
    )
    with tempfile.TemporaryDirectory(prefix="imp-nsis-") as temp:
        subprocess.run(
            [
                seven_zip,
                "x",
                "-tNsis",
                "-ssc-",
                f"-o{temp}",
                *[f"-ir!{name}" for name in sorted(DESKTOP_NAMES)],
                "--",
                str(installer.resolve()),
            ],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            check=True,
        )
        return desktop_payload(Path(temp))


def workflow_identity():
    commit = subprocess.check_output(
        ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True
    ).strip()
    require(re.fullmatch(r"[0-9a-f]{40}", commit), "invalid git commit")
    run = os.environ.get("GITHUB_RUN_ID", "")
    attempt = os.environ.get("GITHUB_RUN_ATTEMPT", "")
    ref = os.environ.get("GITHUB_WORKFLOW_REF", "")
    require(re.fullmatch(POSITIVE, run), "missing or invalid GITHUB_RUN_ID")
    require(re.fullmatch(POSITIVE, attempt), "missing or invalid GITHUB_RUN_ATTEMPT")
    require(
        re.fullmatch(
            r"[\w.-]+/[\w.-]+/\.github/workflows/[^\s@]+@refs/\S+", ref, re.ASCII
        ),
        "missing or invalid GITHUB_WORKFLOW_REF",
    )
    return {
        "gitCommit": commit,
        "workflowRunId": run,
        "workflowRunAttempt": attempt,
        "workflowRef": ref,
    }


def build_receipt(binding, mode, tag, installer, identity):
    require(
        installer.name == f"Imp_{binding['desktopVersion']}_x64-setup.exe",
        "unexpected installer name",
    )
    installer_hash = sha256(installer)
    desktop = extract_desktop(installer)
    require(
        desktop.count(MARKER) == 1,
        "packaged desktop must contain exactly one binding marker",
    )
    require(binding_marker(binding) in desktop, "packaged desktop binding mismatch")
    return {
        "format": 1,
        "mode": mode,
        "tag": tag,
        "installer": installer.name,
        "installerSha256": installer_hash,
        "exeSha256": hashlib.sha256(desktop).hexdigest(),
        **binding,
        **identity,
    }


def verify_receipt(receipt, expected):
    require(
        isinstance(receipt, dict) and receipt.keys() == expected.keys(),
        "invalid build receipt fields",
    )
    for key, value in expected.items():
        recorded = receipt[key]
        require(type(recorded) is type(value), f"invalid build receipt {key}")
        if key == "workflowRunAttempt":
            require(
                re.fullmatch(POSITIVE, recorded),
                "invalid build receipt workflowRunAttempt",
            )
        else:
            require(recorded == value, f"build receipt {key} mismatch")


def assert_unpublished(tag, pages):
    require(isinstance(pages, list) and pages, "invalid GitHub releases response")
    for page in pages:
        require(isinstance(page, list), "invalid GitHub releases page")
        for release in page:
            require(
                isinstance(release, dict)
                and isinstance(release.get("tag_name"), str)
                and release["tag_name"],
                "invalid GitHub release entry",
            )
            require(
                release["tag_name"] != tag,
                "release exists; recover manually per docs/releases.md without replacing published assets",
            )


def unpublished(tag):
    release_tag(tag)
    repo = os.environ.get("GITHUB_REPOSITORY", "")
    require(
        re.fullmatch(r"[\w.-]+/[\w.-]+", repo, re.ASCII),
        "missing or invalid GITHUB_REPOSITORY",
    )
    response = subprocess.check_output(
        ["gh", "api", "--paginate", "--slurp", f"repos/{repo}/releases?per_page=100"]
    )
    assert_unpublished(tag, json.loads(response, object_pairs_hook=unique_object))


def self_test():
    from unittest.mock import patch

    def reject(message, function, *args):
        try:
            function(*args)
        except (ValueError, subprocess.CalledProcessError) as error:
            require(message in str(error), f"expected {message!r}, got {error}")
        else:
            raise AssertionError(f"expected rejection: {message}")

    version = "9.8.7"
    tag = f"v{version}"
    name = f"imp-server-{version}-linux-x86_64.tar.gz"
    identity = {
        "gitCommit": "f" * 40,
        "workflowRunId": "42",
        "workflowRunAttempt": "1",
        "workflowRef": "test/imp/.github/workflows/pair.yml@refs/heads/main",
    }
    with tempfile.TemporaryDirectory(prefix="imp-pairing-test-") as temp:
        directory = Path(temp)
        archive = directory / name
        sidecar = directory / f"{name}.sha256"
        manifest = directory / "server-archive.env"
        installer = directory / f"Imp_{version}_x64-setup.exe"
        payload = directory / "imp-desktop.exe"
        payload_view = directory / "payload"
        payload_view.mkdir()
        payload = payload_view / payload.name

        def make_archive(contents, version_contents=None):
            version_bytes = (
                f"{version}\n".encode("ascii")
                if version_contents is None
                else version_contents
            )
            with tarfile.open(archive, "w:gz") as tar:
                for filename, data in (
                    ("VERSION", version_bytes),
                    ("bin/imp-server", contents),
                ):
                    member = tarfile.TarInfo(f"imp-server-{version}/{filename}")
                    member.size = len(data)
                    tar.addfile(member, io.BytesIO(data))
                link = tarfile.TarInfo(f"imp-server-{version}/bin/alias")
                link.type = tarfile.LNKTYPE
                link.linkname = f"imp-server-{version}/bin/imp-server"
                tar.addfile(link)
            digest = sha256(archive)
            values = (
                version,
                name,
                digest,
                archive.stat().st_size,
                len(version_bytes) + len(contents),
            )
            manifest.write_bytes(
                "".join(
                    f"IMP_SERVER_{key}={value}\n"
                    for (key, _, _), value in zip(FIELDS[:-1], values)
                ).encode("ascii")
            )
            sidecar.write_bytes(f"{digest}  {name}\n".encode("ascii"))

        make_archive(b"server A")
        installer.write_bytes(b"synthetic installer bytes (not NSIS)")
        installer_bytes = installer.read_bytes()
        original_manifest = manifest.read_bytes()
        original_sidecar = sidecar.read_bytes()
        for mode, build_tag in (("release", tag), ("candidate", None)):
            binding = server_binding(directory, mode, build_tag, version)
            marker = binding_marker(binding)
            payload.write_bytes(b"fixture payload\0" + marker + b"\0")
            # This tests receipt logic using a synthetic extracted tree, not NSIS extraction.
            with patch(
                f"{__name__}.extract_desktop",
                side_effect=lambda _: desktop_payload(payload_view),
            ):
                args = (binding, mode, build_tag, installer, identity)
                receipt = build_receipt(*args)
                verify_receipt(
                    receipt,
                    build_receipt(*args[:-1], dict(identity, workflowRunAttempt="2")),
                )
                require(
                    receipt["exeSha256"] == sha256(payload),
                    "wrong packaged executable hash",
                )
                for field, altered in {
                    "format": True,
                    "mode": "other",
                    "tag": "v9.8.8",
                    "gitCommit": "0" * 40,
                    "workflowRunId": "43",
                    "workflowRunAttempt": "0",
                    "workflowRef": "other",
                    "exeSha256": "0" * 64,
                    "serverArchiveSha256": "0" * 64,
                    "serverSource": "other",
                }.items():
                    reject(
                        field,
                        verify_receipt,
                        dict(receipt, **{field: altered}),
                        receipt,
                    )
                reject(
                    "receipt fields",
                    verify_receipt,
                    dict(receipt, extra="field"),
                    receipt,
                )
                installer.write_bytes(b"different installer")
                reject("installerSha256", verify_receipt, receipt, build_receipt(*args))
                installer.write_bytes(installer_bytes)
                (payload_view / "Imp.exe").write_bytes(marker)
                reject("exactly one Imp.exe", build_receipt, *args)
                (payload_view / "Imp.exe").unlink()
                for contents, error in (
                    (b"missing", "exactly one binding marker"),
                    (marker * 2, "exactly one binding marker"),
                    (
                        marker.replace(b"version=9.8.7", b"version=9.8.8"),
                        "binding mismatch",
                    ),
                    (
                        marker.replace(
                            b"source=" + SOURCES[mode].encode("ascii"), b"source=wrong"
                        ),
                        "binding mismatch",
                    ),
                ):
                    payload.write_bytes(contents)
                    reject(error, build_receipt, *args)
                payload.write_bytes(marker)
                make_archive(b"server B")
                new_binding = server_binding(directory, mode, build_tag, version)
                reject("binding mismatch", build_receipt, new_binding, *args[1:])
                make_archive(b"server A")
                original_manifest = manifest.read_bytes()
                original_sidecar = sidecar.read_bytes()

        release_args = (directory, "release", tag, version)
        reject(
            "does not match package.json",
            server_binding,
            directory,
            "release",
            "v9.8.8",
            version,
        )
        reject(
            "must not have a tag", server_binding, directory, "candidate", tag, version
        )
        sidecar.write_bytes(original_sidecar.replace(b"\n", b"\r\n"))
        reject("sidecar mismatch", server_binding, *release_args)
        sidecar.write_bytes(original_sidecar)
        manifest.write_bytes(
            original_manifest.replace(
                b"IMP_SERVER_EXTRACTED_BYTES=14", b"IMP_SERVER_EXTRACTED_BYTES=15"
            )
        )
        reject("extracted byte count mismatch", server_binding, *release_args)
        manifest.write_bytes(
            original_manifest.replace(
                b"IMP_SERVER_ARCHIVE_BYTES=", b"IMP_SERVER_ARCHIVE_BYTES=1"
            )
        )
        reject("archive byte count mismatch", server_binding, *release_args)
        manifest.write_bytes(original_manifest)
        archive.write_bytes(b"X" + archive.read_bytes()[1:])
        reject("SHA-256 mismatch", server_binding, *release_args)
        make_archive(b"server A", b"9.8.8\n")
        reject("VERSION mismatch", server_binding, *release_args)

    assert_unpublished(tag, [[]])
    assert_unpublished(tag, [[{"tag_name": tag + "0"}]])
    for draft in (True, False):
        reject(
            "release exists",
            assert_unpublished,
            tag,
            [
                [{"tag_name": "v0.0.1"}],
                [{"tag_name": tag, "draft": draft, "assets": []}],
            ],
        )
    for malformed in ([], {}, [{}], [[{"tag_name": None}]]):
        reject("invalid GitHub", assert_unpublished, tag, malformed)
    with (
        patch.dict(os.environ, {"GITHUB_REPOSITORY": "test/imp"}),
        patch(
            "subprocess.check_output",
            side_effect=subprocess.CalledProcessError(1, "gh"),
        ),
    ):
        reject("non-zero exit", unpublished, tag)
    print(
        "Release pairing self-test passed (synthetic artifacts; NSIS extraction not exercised)."
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    commands = parser.add_subparsers(dest="command")
    for command in ("bind", "receipt", "verify"):
        sub = commands.add_parser(command)
        sub.add_argument("--mode", choices=SOURCES, required=True)
        sub.add_argument("--tag")
        sub.add_argument("--directory", type=Path, required=True)
        if command == "bind":
            sub.add_argument("--env-out", type=Path, required=True)
        else:
            sub.add_argument("--installer", type=Path, required=True)
            sub.add_argument(
                "--out" if command == "receipt" else "--receipt",
                type=Path,
                required=True,
            )
    commands.add_parser("unpublished").add_argument("--tag", required=True)
    args = parser.parse_args()

    if args.self_test and args.command is None:
        self_test()
    elif args.self_test or args.command is None:
        parser.error("choose a command or --self-test")
    elif args.command == "unpublished":
        unpublished(args.tag)
    else:
        binding = server_binding(
            args.directory,
            args.mode,
            args.tag,
            read_json(ROOT / "package.json").get("version"),
        )
        if args.command == "bind":
            with args.env_out.open("ab") as env:
                env.write(
                    "".join(
                        f"IMP_SERVER_{name}={binding[key]}\n" for name, key, _ in FIELDS
                    ).encode("ascii")
                )
            print(f"Bound {args.mode} build to {binding['serverArchiveSha256']}")
        else:
            receipt = build_receipt(
                binding, args.mode, args.tag, args.installer, workflow_identity()
            )
            if args.command == "receipt":
                args.out.write_bytes(
                    (json.dumps(receipt, indent=2) + "\n").encode("utf-8")
                )
            else:
                verify_receipt(read_json(args.receipt), receipt)
            print(
                f"{args.command}: {args.mode} NSIS payload {receipt['exeSha256']} "
                f"matches server archive {receipt['serverArchiveSha256']}"
            )


if __name__ == "__main__":
    try:
        main()
    except (
        OSError,
        ValueError,
        tarfile.TarError,
        subprocess.CalledProcessError,
    ) as error:
        sys.exit(f"error: {error}")
