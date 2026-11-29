"""Provision the installed loopback gateway without exporting or storing its pairing token."""

from __future__ import annotations

import asyncio
import base64
import errno
import http.client
import json
import os
import re
import secrets
import shlex
import signal
import socket
import ssl
import stat
import subprocess
import sys
import time
from collections.abc import Callable, Iterator
from contextlib import contextmanager, suppress
from dataclasses import dataclass
from pathlib import Path
from typing import IO, Any
from urllib.parse import SplitResult, urlsplit

from websockets.asyncio.client import connect
from websockets.exceptions import InvalidStatus

from .external_env import external_env
from .gateway import token_digest, valid_pairing_token
from .protocol import HelloMessage, decode_server_message
from .websocket_logging import websocket_logger

try:
    import fcntl
    import grp
    import pwd
except ImportError:  # Keep desktop imports/builds working outside Linux.
    fcntl = None  # type: ignore[assignment]

_UNIT = "imp-gateway.service"
_CONFIG_NAME = "gateway.env"
_LOCK_NAME = "gateway.env.lock"
_CONFIG_KEY = "IMP_GATEWAY_TOKEN_SHA256"
_GATEWAY_HOST = "127.0.0.1"
_GATEWAY_PORT = 8788
_RELAY_PORT = 8787
# Loopback verification dials only this TCP endpoint; URL authority, SNI and Host stay public.
_LOOPBACK_ENDPOINT = ("127.0.0.1", 443)
_TIMEOUT = 5
_MAX_CONFIG_BYTES = 4096
_DIGEST_LINE = re.compile(r"^IMP_GATEWAY_TOKEN_SHA256[ \t]*=[ \t]*([0-9a-fA-F]{64})$")
_PROPERTIES = (
    "LoadState",
    "FragmentPath",
    "DropInPaths",
    "NeedDaemonReload",
    "Type",
    "ExecStart",
    "EnvironmentFiles",
    "Restart",
    "RestartUSec",
    "NoNewPrivileges",
    "UnitFileState",
    "ActiveState",
)
_SHIPPED_UNIT = (
    "[Unit]\n"
    "Description=Imp authenticated remote gateway\n"
    "After=network.target imp-relay.service\n"
    "Wants=imp-relay.service\n"
    "\n"
    "[Service]\n"
    "Type=simple\n"
    "EnvironmentFile=%h/.config/imp/gateway.env\n"
    "ExecStart=%h/.local/share/imp/current/bin/imp-server gateway --host 127.0.0.1 --port 8788 --relay-url ws://127.0.0.1:8787\n"
    "Restart=on-failure\n"
    "RestartSec=2\n"
    "NoNewPrivileges=true\n"
    "\n"
    "[Install]\n"
    "WantedBy=default.target\n"
).encode("ascii")


class DirectWssError(Exception):
    """A concise, credential-safe command failure."""


class AtomicWriteError(DirectWssError):
    def __init__(self, *, replaced: bool) -> None:
        super().__init__("could not atomically write gateway.env")
        self.replaced = replaced


@dataclass(frozen=True)
class ServiceState:
    active: bool
    enabled: bool


@dataclass(frozen=True)
class ConfigInspection:
    syntax: str
    mode: str
    directory_mode: str
    digest: bytes | None
    data: bytes | None
    exists: bool
    path: str = "supported"


def _supported_platform() -> None:
    if not sys.platform.startswith("linux") or fcntl is None:
        raise DirectWssError("Direct WSS requires Linux user-systemd")
    if os.geteuid() == 0:
        raise DirectWssError("run Direct WSS as the installed target user, not root")


def _user_home() -> tuple[int, str]:
    uid = os.geteuid()
    home = str(Path.home())
    if not home.startswith("/") or home == "/":
        raise DirectWssError("the target user's home directory is unavailable")
    return uid, home


def _directory_flags() -> int:
    return os.O_RDONLY | os.O_DIRECTORY | os.O_CLOEXEC | os.O_NOFOLLOW


def _open_home_component(parent_fd: int, name: str, uid: int) -> int:
    try:
        fd = os.open(name, _directory_flags(), dir_fd=parent_fd)
    except OSError:
        raise DirectWssError("the target user's home directory is unsafe") from None
    try:
        info = os.fstat(fd)
    except OSError:
        os.close(fd)
        raise DirectWssError("the target user's home directory is unsafe") from None
    mode = stat.S_IMODE(info.st_mode)
    if (
        not stat.S_ISDIR(info.st_mode)
        or info.st_uid not in {0, uid}
        or (mode & 0o022 and not (info.st_uid == 0 and mode & stat.S_ISVTX))
    ):
        os.close(fd)
        raise DirectWssError("the target user's home directory is unsafe")
    return fd


def _private_primary_group(gid: int, uid: int) -> bool:
    """Whether the enumerable account database shows gid as the target user's unshared primary group.

    Only accounts and groups visible through pwd/grp enumeration are considered; account sources
    that do not enumerate fully can still grant access this check cannot see.
    """
    try:
        user = pwd.getpwuid(uid)
        grp.getgrgid(gid)
        groups = [group for group in grp.getgrall() if group.gr_gid == gid]
        accounts = pwd.getpwall()
    except (KeyError, OSError):
        return False
    # Requiring the target user in the enumeration rejects account sources getpwall cannot list.
    return (
        user.pw_gid == gid
        and bool(groups)
        and any(account.pw_uid == uid and account.pw_gid == gid for account in accounts)
        and all(account.pw_uid == uid for account in accounts if account.pw_gid == gid)
        and all(member == user.pw_name for group in groups for member in group.gr_mem)
    )


def _access_acl(fd: int) -> bool:
    """Whether the directory carries an extended access ACL; inspection errors fail closed."""
    try:
        os.getxattr(fd, "system.posix_acl_access")
    except OSError as error:
        return error.errno not in {errno.ENODATA, errno.ENOTSUP, errno.EOPNOTSUPP}
    return True


def _open_directory(
    parent_fd: int,
    name: str,
    uid: int,
    *,
    display: str,
    create: bool = False,
    allow_private_group: bool = False,
) -> int:
    created = False
    try:
        fd = os.open(name, _directory_flags(), dir_fd=parent_fd)
    except FileNotFoundError:
        if not create:
            raise
        try:
            os.mkdir(name, 0o700, dir_fd=parent_fd)
            created = True
        except FileExistsError:
            pass
        try:
            fd = os.open(name, _directory_flags(), dir_fd=parent_fd)
        except OSError:
            raise DirectWssError(f"{display} is not a safe directory") from None
    except OSError:
        raise DirectWssError(f"{display} is not a safe directory") from None
    try:
        info = os.fstat(fd)
    except OSError:
        os.close(fd)
        raise DirectWssError(f"{display} is not a safe directory") from None
    mode = stat.S_IMODE(info.st_mode)
    problem = None
    if not stat.S_ISDIR(info.st_mode):
        problem = "is not a safe directory"
    elif info.st_uid != uid:
        problem = "is not owned by the target user"
    elif mode & 0o002:
        problem = "is world-writable"
    elif mode & 0o020 and not allow_private_group:
        # Only ~/.config/imp opens without the exception; its policy is exactly 0700.
        problem = "must be owned by the target user with mode 0700"
    elif mode & 0o020 and not _private_primary_group(info.st_gid, uid):
        problem = "is group-writable by a group not shown private to the target user"
    elif mode & 0o020 and _access_acl(fd):
        problem = "is group-writable and has an extended access ACL that could not be excluded"
    if problem is not None:
        os.close(fd)
        raise DirectWssError(f"{display} {problem}")
    if created:
        try:
            os.fchmod(fd, 0o700)
        except OSError:
            os.close(fd)
            raise DirectWssError("could not secure the configuration directory") from None
    return fd


@contextmanager
def _open_home() -> Iterator[tuple[int, str, int]]:
    uid, home = _user_home()
    fd = os.open("/", _directory_flags())
    try:
        for component in home.split("/")[1:]:
            if not component or component in {".", ".."}:
                raise DirectWssError("the target user's home directory is unsafe")
            next_fd = _open_home_component(fd, component, uid)
            os.close(fd)
            fd = next_fd
        if os.fstat(fd).st_uid != uid:
            raise DirectWssError("the target user's home directory is not owned by that user")
        yield uid, home, fd
    finally:
        os.close(fd)


def _config_directory(home_fd: int, uid: int, *, create: bool, private: bool = True) -> int:
    config_fd = _open_directory(
        home_fd, ".config", uid, display="~/.config", create=create, allow_private_group=True
    )
    try:
        imp_fd = _open_directory(config_fd, "imp", uid, display="~/.config/imp", create=create)
    finally:
        os.close(config_fd)
    if private and stat.S_IMODE(os.fstat(imp_fd).st_mode) != 0o700:
        os.close(imp_fd)
        raise DirectWssError("~/.config/imp must be owned by the target user with mode 0700")
    return imp_fd


def _read_regular_file(dir_fd: int, name: str, uid: int, *, max_bytes: int) -> tuple[bytes, os.stat_result]:
    try:
        fd = os.open(name, os.O_RDONLY | os.O_CLOEXEC | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=dir_fd)
    except FileNotFoundError:
        raise
    except OSError:
        raise DirectWssError("configuration file is not a safe regular file") from None
    try:
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode) or info.st_uid != uid or info.st_nlink != 1:
            raise DirectWssError("configuration file is not a safe regular file")
        chunks: list[bytes] = []
        size = 0
        while size <= max_bytes:
            chunk = os.read(fd, min(1024, max_bytes + 1 - size))
            if not chunk:
                break
            chunks.append(chunk)
            size += len(chunk)
        if size > max_bytes:
            raise DirectWssError("configuration file is too large")
        return b"".join(chunks), info
    finally:
        os.close(fd)


def _parse_config(data: bytes) -> bytes:
    if b"\x00" in data:
        raise DirectWssError("gateway.env has unsupported or malformed content")
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError:
        raise DirectWssError("gateway.env has unsupported or malformed content") from None
    digests: list[str] = []
    for line in text.split("\n"):
        stripped = line.removesuffix("\r").strip(" \t")
        if not stripped or stripped.startswith("#"):
            continue
        match = _DIGEST_LINE.fullmatch(stripped)
        if match is None:
            raise DirectWssError("gateway.env has unsupported or malformed content")
        digests.append(match.group(1))
    if len(digests) != 1:
        raise DirectWssError("gateway.env must contain exactly one token digest assignment")
    return bytes.fromhex(digests[0])


def _inspect_config(dir_fd: int, uid: int, *, require_private: bool) -> ConfigInspection:
    try:
        data, info = _read_regular_file(dir_fd, _CONFIG_NAME, uid, max_bytes=_MAX_CONFIG_BYTES)
    except FileNotFoundError:
        return ConfigInspection("missing", "unavailable", "0700 private", None, None, False)
    mode = stat.S_IMODE(info.st_mode)
    mode_text = f"{mode:04o} {'private' if mode == 0o600 else 'not private'}"
    if require_private and mode != 0o600:
        raise DirectWssError("gateway.env must be owned by the target user with mode 0600")
    digest = _parse_config(data)
    return ConfigInspection("valid", mode_text, "0700 private", digest, data, True)


def _lock_mutations(dir_fd: int, uid: int) -> int:
    flags = os.O_RDWR | os.O_CLOEXEC | os.O_NOFOLLOW | os.O_NONBLOCK
    created = False
    try:
        fd = os.open(_LOCK_NAME, flags | os.O_CREAT | os.O_EXCL, 0o600, dir_fd=dir_fd)
        created = True
    except FileExistsError:
        try:
            fd = os.open(_LOCK_NAME, flags, dir_fd=dir_fd)
        except OSError:
            raise DirectWssError("could not safely open the Direct WSS mutation lock") from None
    except OSError:
        raise DirectWssError("could not safely open the Direct WSS mutation lock") from None
    if created:
        try:
            os.fchmod(fd, 0o600)
        except OSError:
            os.close(fd)
            raise DirectWssError("could not secure the Direct WSS mutation lock") from None
    info = os.fstat(fd)
    if (
        not stat.S_ISREG(info.st_mode)
        or info.st_uid != uid
        or info.st_nlink != 1
        or stat.S_IMODE(info.st_mode) != 0o600
    ):
        os.close(fd)
        raise DirectWssError("Direct WSS mutation lock has unsafe ownership or permissions")
    assert fcntl is not None
    try:
        fcntl.flock(fd, fcntl.LOCK_EX)
    except OSError:
        os.close(fd)
        raise DirectWssError("could not acquire the Direct WSS mutation lock") from None
    return fd


def _atomic_replace(dir_fd: int, data: bytes) -> None:
    staged = f".gateway.env.tmp.{secrets.token_hex(8)}"
    fd: int | None = None
    staged_created = False
    replaced = False
    try:
        fd = os.open(
            staged,
            os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_CLOEXEC | os.O_NOFOLLOW,
            0o600,
            dir_fd=dir_fd,
        )
        staged_created = True
        os.fchmod(fd, 0o600)
        view = memoryview(data)
        while view:
            written = os.write(fd, view)
            if written <= 0:
                raise OSError("short write")
            view = view[written:]
        os.fsync(fd)
        os.close(fd)
        fd = None
        os.replace(staged, _CONFIG_NAME, src_dir_fd=dir_fd, dst_dir_fd=dir_fd)
        replaced = True
    except BaseException:
        if staged_created and not replaced:
            try:
                os.stat(staged, dir_fd=dir_fd, follow_symlinks=False)
            except FileNotFoundError:
                replaced = True
            except OSError:
                replaced = True
        raise AtomicWriteError(replaced=replaced) from None
    finally:
        if fd is not None:
            with suppress(OSError):
                os.close(fd)
        if staged_created:
            try:
                os.unlink(staged, dir_fd=dir_fd)
            except FileNotFoundError:
                pass
            except OSError:
                pass


def _restore_config(dir_fd: int, previous: bytes | None) -> None:
    if previous is None:
        try:
            os.unlink(_CONFIG_NAME, dir_fd=dir_fd)
        except FileNotFoundError:
            return
        except OSError:
            raise DirectWssError("could not remove the generated gateway.env during rollback") from None
    else:
        _atomic_replace(dir_fd, previous)


def _systemctl(*args: str) -> subprocess.CompletedProcess[str]:
    try:
        return subprocess.run(
            ("systemctl", "--user", *args),
            capture_output=True,
            text=True,
            timeout=_TIMEOUT,
            check=False,
            env=external_env(),
            # A terminal-group SIGTERM/SIGHUP must not reach systemctl and interrupt rollback.
            start_new_session=True,
        )
    except (OSError, subprocess.TimeoutExpired):
        raise DirectWssError("the user systemd manager could not be reached") from None


def _property_map(output: str) -> dict[str, str]:
    result: dict[str, str] = {}
    for line in output.splitlines():
        key, separator, value = line.partition("=")
        if separator:
            result[key] = value
    return result


def _unit_file(home_fd: int, uid: int, home: str) -> str:
    try:
        config_fd = _open_directory(home_fd, ".config", uid, display="~/.config", allow_private_group=True)
        try:
            systemd_fd = _open_directory(
                config_fd, "systemd", uid, display="~/.config/systemd", allow_private_group=True
            )
        finally:
            os.close(config_fd)
        try:
            user_fd = _open_directory(
                systemd_fd, "user", uid, display="~/.config/systemd/user", allow_private_group=True
            )
        finally:
            os.close(systemd_fd)
    except FileNotFoundError:
        raise DirectWssError("the installed gateway unit path is missing") from None
    try:
        try:
            data, info = _read_regular_file(user_fd, _UNIT, uid, max_bytes=16_384)
        except FileNotFoundError:
            raise DirectWssError("the installed gateway unit is missing") from None
        if stat.S_IMODE(info.st_mode) & 0o022:
            raise DirectWssError("the installed gateway unit has unsafe permissions")
        if data != _SHIPPED_UNIT:
            raise DirectWssError("the installed gateway unit differs from the supported bundle unit")
        try:
            os.stat(f"{_UNIT}.d", dir_fd=user_fd, follow_symlinks=False)
        except FileNotFoundError:
            pass
        else:
            raise DirectWssError("gateway unit drop-ins are not supported")
        return os.path.join(home, ".config/systemd/user", _UNIT)
    finally:
        os.close(user_fd)


def _expected_exec_start(value: str, home: str) -> bool:
    binary = os.path.join(home, ".local/share/imp/current/bin/imp-server")
    paths = [path.strip() for path in re.findall(r"(?:^|\{ )path=([^;}]*)", value)]
    raw_argv = re.findall(r"argv\[\]=(.*?)(?=\s*;\s*|\s*\})", value)
    if len(raw_argv) != 1:
        return False
    try:
        argv = shlex.split(raw_argv[0])
    except ValueError:
        return False
    return paths == [binary] and argv == [
        binary,
        "gateway",
        "--host",
        _GATEWAY_HOST,
        "--port",
        str(_GATEWAY_PORT),
        "--relay-url",
        f"ws://{_GATEWAY_HOST}:{_RELAY_PORT}",
    ]


def _expected_environment_files(value: str, home: str) -> bool:
    expected = os.path.join(home, ".config/imp", _CONFIG_NAME)
    return value.strip() == f"{expected} (ignore_errors=no)"


def _service_preflight(home_fd: int, home: str) -> ServiceState:
    expected_fragment = _unit_file(home_fd, os.geteuid(), home)
    shown = _systemctl("show", _UNIT, "--property=" + ",".join(_PROPERTIES))
    if shown.returncode != 0:
        raise DirectWssError("the gateway unit is not available in the user systemd manager")
    props = _property_map(shown.stdout)
    expected_values = {
        "LoadState": "loaded",
        "FragmentPath": expected_fragment,
        "DropInPaths": "",
        "NeedDaemonReload": "no",
        "Type": "simple",
        "Restart": "on-failure",
        "RestartUSec": "2s",
        "NoNewPrivileges": "yes",
    }
    if any(props.get(key) != value for key, value in expected_values.items()):
        raise DirectWssError("the manager's loaded gateway unit is unsupported or differs from disk")
    if not _expected_exec_start(props.get("ExecStart", ""), home):
        raise DirectWssError("the manager's loaded gateway command is not the supported loopback command")
    if not _expected_environment_files(props.get("EnvironmentFiles", ""), home):
        raise DirectWssError("the manager's loaded gateway environment file is unsupported")
    unit_state = props.get("UnitFileState")
    active_state = props.get("ActiveState")
    if unit_state not in {"enabled", "disabled"} or active_state not in {"active", "inactive"}:
        raise DirectWssError("the gateway must be in a normal enabled or disabled, active or inactive state")
    active_check = _systemctl("is-active", "--quiet", _UNIT)
    enabled_check = _systemctl("is-enabled", "--quiet", _UNIT)
    active = active_state == "active"
    enabled = unit_state == "enabled"
    if active_check.returncode != (0 if active else 3) or enabled_check.returncode != (0 if enabled else 1):
        raise DirectWssError("the gateway manager state is inconsistent")
    return ServiceState(active, enabled)


def _systemctl_action(*args: str) -> None:
    if _systemctl(*args).returncode != 0:
        raise DirectWssError("a gateway systemd operation failed")


def _restore_service(
    before: ServiceState,
    *,
    operation_attempted: bool,
    config_restored: bool,
) -> list[str]:
    if not operation_attempted and config_restored:
        return []
    failures: list[str] = []
    active_after = before.active and config_restored
    if operation_attempted or not config_restored:
        try:
            _systemctl_action("restart" if active_after else "stop", _UNIT)
        except DirectWssError:
            failures.append("restore the previous gateway active state")
    if operation_attempted:
        try:
            _systemctl_action("enable" if before.enabled else "disable", _UNIT)
        except DirectWssError:
            failures.append("restore the previous gateway enabled state")
    try:
        active_check = _systemctl("is-active", "--quiet", _UNIT)
        if active_check.returncode != (0 if active_after else 3):
            failures.append("verify the previous gateway active state")
    except DirectWssError:
        failures.append("verify the previous gateway active state")
    if operation_attempted:
        try:
            enabled_check = _systemctl("is-enabled", "--quiet", _UNIT)
            if enabled_check.returncode != (0 if before.enabled else 1):
                failures.append("verify the previous gateway enabled state")
        except DirectWssError:
            failures.append("verify the previous gateway enabled state")
    if failures:
        try:
            _systemctl_action("stop", _UNIT)
        except DirectWssError:
            failures.append("stop the gateway")
    return failures


def _gateway_health() -> bool:
    connection = http.client.HTTPConnection(_GATEWAY_HOST, _GATEWAY_PORT, timeout=_TIMEOUT)
    try:
        connection.request("GET", "/healthz")
        response = connection.getresponse()
        body = response.read(1024)
        if response.status != 200:
            return False
        try:
            return bool(json.loads(body, object_pairs_hook=lambda pairs: pairs) == [("status", "ok")])
        except (json.JSONDecodeError, UnicodeDecodeError):
            return False
    except (OSError, http.client.HTTPException):
        return False
    finally:
        connection.close()


async def _state_hello(port: int, token: str | None = None) -> bool:
    try:
        async with connect(
            f"ws://{_GATEWAY_HOST}:{port}/state",
            open_timeout=_TIMEOUT,
            close_timeout=2,
            proxy=None,
            logger=websocket_logger(),
        ) as connection:
            if token is not None:
                await connection.send(json.dumps({"type": "auth", "token": token}, separators=(",", ":")))
            frame = await asyncio.wait_for(connection.recv(), timeout=_TIMEOUT)
    except Exception:
        return False
    if not isinstance(frame, str):
        return False
    decoded = decode_server_message(frame)
    return decoded.ok and isinstance(decoded.value, HelloMessage) and decoded.value.protocol == 2


def _verify_gateway(token: str) -> None:
    deadline = time.monotonic() + _TIMEOUT
    while time.monotonic() < deadline:
        if _gateway_health() and asyncio.run(_state_hello(_GATEWAY_PORT, token)):
            return
        time.sleep(0.1)
    raise DirectWssError("gateway did not become healthy and authenticate within the readiness timeout")


def _public_url(value: str, loopback: bool = False) -> SplitResult:
    try:
        parts = urlsplit(value)
        valid = (
            parts.scheme == "wss"
            and parts.hostname
            and parts.username is None
            and parts.password is None
            and parts.path == "/state"
            and not any(char.isspace() or ord(char) < 32 or ord(char) == 127 for char in value)
            and not any(char in value for char in "?#\\%")
            and not parts.netloc.endswith(":")
            and (parts.port is None or 0 < parts.port <= 65535)
            and (not loopback or parts.port in (None, 443))
        )
    except ValueError:
        valid = False
    if not valid:
        raise DirectWssError(
            "public URL must be wss://HOST[:PORT]/state without credentials, query or fragment"
        )
    return parts


_CODE_HOST = re.compile(
    r"(?=.{1,253}\Z)(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)*[a-z](?:[a-z0-9-]{0,61}[a-z0-9])?"
    r"|(?:(?:0|[1-9][0-9]{0,2})\.){3}(?:0|[1-9][0-9]{0,2})",
    re.ASCII,
)
_CODE_ENDPOINT = re.compile(r"wss://([^/:]+)(?::([1-9][0-9]{0,4}))?/state", re.ASCII)


def _code_endpoint(value: str) -> bool:
    """True when value is exactly representable in a connection code (no normalization)."""
    match = _CODE_ENDPOINT.fullmatch(value)
    if match is None or (match[2] is not None and int(match[2]) > 65535):
        return False
    host = match[1]
    if not _CODE_HOST.fullmatch(host) or any(label.startswith("xn--") for label in host.split(".")):
        return False
    octets = host.split(".")
    return not (len(octets) == 4 and all(octet.isdigit() for octet in octets)) or all(
        int(octet) <= 255 for octet in octets
    )


def _connection_code(endpoint: str, token: str) -> str | None:
    """Code for a representable endpoint, else None; an invalid token is a fault, never a fallback."""
    if not valid_pairing_token(token):
        raise DirectWssError("secure pairing token generation failed")
    if not _code_endpoint(endpoint):
        return None
    encoded = base64.urlsafe_b64encode(endpoint.encode("ascii")).rstrip(b"=").decode("ascii")
    return f"imp1.{encoded}.{token}"


def _public_http_get(
    parts: SplitResult, path: str, context: ssl.SSLContext, loopback: bool = False
) -> tuple[int, bytes]:
    assert parts.hostname is not None
    # Bound the whole response, including drip-fed headers/body, not just each socket read.
    if any(signal.getitimer(signal.ITIMER_REAL)):
        raise DirectWssError("public verification requires an unarmed real-time timer")

    def expired(signum: int, frame: object) -> None:
        raise TimeoutError

    previous_handler = signal.signal(signal.SIGALRM, expired)
    connection = http.client.HTTPSConnection(
        parts.hostname, parts.port or 443, timeout=_TIMEOUT, context=context
    )
    if loopback:
        # TCP-only override: TLS server_hostname and the Host header still use the public name.
        connection._create_connection = lambda address, timeout, source: socket.create_connection(  # type: ignore[attr-defined]
            _LOOPBACK_ENDPOINT, timeout, source
        )
    try:
        signal.setitimer(signal.ITIMER_REAL, _TIMEOUT)
        connection.request("GET", path)
        response = connection.getresponse()
        body = response.read(1024) if path.endswith("/healthz") and response.status == 200 else b""
        return response.status, body
    finally:
        signal.setitimer(signal.ITIMER_REAL, 0)
        signal.signal(signal.SIGALRM, previous_handler)
        connection.close()


class _NoRedirectConnect(connect):
    def process_redirect(self, exc: Exception) -> Exception | str:
        return exc


def _public_connect(url: str, context: ssl.SSLContext, loopback: bool = False) -> _NoRedirectConnect:
    # Refuse redirects/proxies; single-threaded asyncio TLS avoids reproduced sync-client handshake stalls.
    dial: dict[str, Any] = {"host": _LOOPBACK_ENDPOINT[0], "port": _LOOPBACK_ENDPOINT[1]} if loopback else {}
    return _NoRedirectConnect(
        url,
        ssl=context,
        proxy=None,
        open_timeout=_TIMEOUT,
        close_timeout=2,
        logger=websocket_logger(),
        **dial,
    )


async def _public_state_frame(url: str, token: str, context: ssl.SSLContext, loopback: bool) -> object:
    async with _public_connect(url, context, loopback) as connection:
        await connection.send(json.dumps({"type": "auth", "token": token}, separators=(",", ":")))
        return await asyncio.wait_for(connection.recv(), timeout=_TIMEOUT)


async def _public_open(url: str, context: ssl.SSLContext, loopback: bool) -> None:
    async with _public_connect(url, context, loopback):
        pass


def _verify_public(parts: SplitResult, token: str, loopback: bool = False) -> None:
    try:
        context = ssl.create_default_context()
        frame = asyncio.run(_public_state_frame(parts.geturl(), token, context, loopback))
        decoded = decode_server_message(frame) if isinstance(frame, str) else None
        if (
            decoded is None
            or not decoded.ok
            or not isinstance(decoded.value, HelloMessage)
            or decoded.value.protocol != 2
        ):
            raise DirectWssError("public state endpoint did not authenticate with a protocol-v2 hello")
        for path in ("/ingest", "/action-consumer", "/unknown"):
            status, _ = _public_http_get(parts, path, context, loopback)
            if status != 404:
                raise DirectWssError("public forbidden route did not return HTTP 404")
            try:
                asyncio.run(_public_open(f"wss://{parts.netloc}{path}", context, loopback))
            except InvalidStatus as error:
                if error.response.status_code == 404:
                    continue
            raise DirectWssError("public forbidden route did not return WebSocket HTTP 404")
        status, body = _public_http_get(parts, "/healthz", context, loopback)
        if status != 404 and (
            status != 200 or json.loads(body, object_pairs_hook=lambda pairs: pairs) != [("status", "ok")]
        ):
            raise DirectWssError("public health endpoint must be absent or return minimal gateway health")
    except DirectWssError:
        raise
    except Exception:
        raise DirectWssError(
            "public WSS verification failed (TLS, connection, authentication or route policy)"
        ) from None


def _require_tty() -> None:
    if not sys.stdin.isatty() or not sys.stdout.isatty():
        raise DirectWssError("setup and rotate require interactive stdin and stdout")


def _write_pairing_token(token: str, stdout: IO[str], code: str | None = None) -> None:
    try:
        if code is not None:
            stdout.write("Imp Direct connection code (shown once; contains the pairing token; not stored):\n")
            stdout.write(code + "\n")
            stdout.write("Manual fallback with the same credential (enter the URL separately):\n")
        stdout.write("Direct WSS pairing token (shown once; not stored):\n")
        stdout.write(token + "\n")
        stdout.flush()
    except OSError:
        if stdout is sys.stdout:
            with suppress(OSError, ValueError):
                fd = os.open(os.devnull, os.O_WRONLY)
                try:
                    os.dup2(fd, stdout.fileno())
                finally:
                    os.close(fd)
        raise


@contextmanager
def _interrupt_signals() -> Iterator[Callable[[], None]]:
    """Defer signals inside exception handlers, then check before token handoff.

    The first signal interrupts ordinary mutation immediately. During rollback an
    exception is active, so signals cannot interrupt restoration.
    """
    interrupted = False
    closing = False

    def check_interrupted() -> None:
        if interrupted:
            raise KeyboardInterrupt

    def interrupt(signum: int, frame: object) -> None:
        nonlocal interrupted
        if not interrupted:
            interrupted = True
            if not closing and sys.exception() is None:
                raise KeyboardInterrupt

    signums = (signal.SIGINT, signal.SIGTERM, signal.SIGHUP)
    previous = {signum: signal.getsignal(signum) for signum in signums}
    try:
        for signum in signums:
            signal.signal(signum, interrupt)
        try:
            yield check_interrupted
        finally:
            closing = True
    finally:
        # Restored original handlers may raise or terminate; block only until all are back in place.
        previous_mask = signal.pthread_sigmask(signal.SIG_BLOCK, signums)
        try:
            for signum, handler in previous.items():
                signal.signal(signum, handler)
        finally:
            signal.pthread_sigmask(signal.SIG_SETMASK, previous_mask)


def _mutate(
    command: str, stdout: IO[str], public_url: SplitResult | None = None, loopback: bool = False
) -> None:
    _supported_platform()
    with _open_home() as (uid, home, home_fd):
        try:
            config_fd = _config_directory(home_fd, uid, create=False)
        except FileNotFoundError:
            config_fd = None
        if config_fd is None:
            if command == "rotate":
                raise DirectWssError("rotate requires an existing supported gateway.env")
        else:
            try:
                existing = _inspect_config(config_fd, uid, require_private=True)
                if command == "setup" and existing.exists:
                    stdout.write("Direct WSS is already configured; no changes made.\n")
                    if public_url is not None:
                        stdout.write(
                            "Public verification not performed; use rotate to verify with a new token.\n"
                        )
                    return
                if command == "rotate" and not existing.exists:
                    raise DirectWssError("rotate requires an existing supported gateway.env")
            finally:
                os.close(config_fd)
        _require_tty()
        config_fd = _config_directory(home_fd, uid, create=True)
        lock_fd: int | None = None
        try:
            lock_fd = _lock_mutations(config_fd, uid)
            existing = _inspect_config(config_fd, uid, require_private=True)
            if command == "setup" and existing.exists:
                stdout.write("Direct WSS is already configured; no changes made.\n")
                if public_url is not None:
                    stdout.write(
                        "Public verification not performed; use rotate to verify with a new token.\n"
                    )
                return
            if command == "rotate" and not existing.exists:
                raise DirectWssError("rotate requires an existing supported gateway.env")
            before = _service_preflight(home_fd, home)
            if command == "rotate" and public_url is not None and not before.active:
                raise DirectWssError("rotate with public verification requires an already active gateway")
            if command == "setup" and before.active:
                raise DirectWssError("setup cannot replace credentials while the gateway is already active")
            if (command == "setup" or before.active) and not asyncio.run(_state_hello(_RELAY_PORT)):
                raise DirectWssError("the local relay is unavailable or did not send a protocol-v2 hello")
            token = secrets.token_urlsafe(32)
            if not valid_pairing_token(token):
                raise DirectWssError("secure pairing token generation failed")
            digest = token_digest(token)
            old_data = existing.data
            new_data = f"{_CONFIG_KEY}={digest.hex()}\n".encode("ascii")
            config_replaced = False
            service_operation_attempted = False
            with _interrupt_signals() as check_interrupted:
                try:
                    _atomic_replace(config_fd, new_data)
                    config_replaced = True
                    if command == "setup":
                        service_operation_attempted = True
                        _systemctl_action("enable", "--now", _UNIT)
                    elif before.active:
                        service_operation_attempted = True
                        _systemctl_action("restart", _UNIT)
                    if command == "setup" or before.active:
                        if _systemctl("is-active", "--quiet", _UNIT).returncode != 0:
                            raise DirectWssError("the gateway service did not become active")
                        expected_enabled = command == "setup" or before.enabled
                        if _systemctl("is-enabled", "--quiet", _UNIT).returncode != (
                            0 if expected_enabled else 1
                        ):
                            raise DirectWssError("the gateway enabled state changed unexpectedly")
                        _verify_gateway(token)
                        if public_url is not None:
                            _verify_public(public_url, token, loopback)
                            stdout.write(
                                "Public WSS endpoint: verified locally, not from outside the router.\n"
                                if loopback
                                else "Public WSS endpoint: verified.\n"
                            )
                        stdout.write(
                            "Gateway: locally verified; enabled for boot.\n"
                            if expected_enabled
                            else "Gateway: locally verified; boot enablement remains disabled.\n"
                        )
                    else:
                        stdout.write(
                            "Credential rotated; gateway remains stopped and enablement is unchanged.\n"
                        )
                    stdout.write(
                        f"Public state URL: {public_url.geturl()}\n"
                        if public_url is not None
                        else "Public state URL: wss://<your-public-host>/state\n"
                        "Configure your TLS proxy to forward approved routes to 127.0.0.1:8788.\n"
                    )
                    code = _connection_code(public_url.geturl(), token) if public_url is not None else None
                    stdout.write("In Imp, choose Use remote Imp credentials.\n")
                    if code is not None:
                        stdout.write("Paste the private code, or enter the state URL and pairing token.\n")
                    elif public_url is not None:
                        stdout.write(
                            "No connection code for this URL. Enter the URL and pairing token manually.\n"
                        )
                    else:
                        stdout.write("Enter the public state URL and pairing token manually.\n")
                    stdout.write("Review the endpoint, then select Save and connect.\n")
                    check_interrupted()
                    if code is None:
                        _write_pairing_token(token, stdout)
                    else:
                        _write_pairing_token(token, stdout, code)
                except BaseException as error:
                    rollback_failures: list[str] = []
                    # A signal can land after the replace but before config_replaced is set; only a
                    # clean AtomicWriteError(replaced=False) proves the old bytes are still in place.
                    config_may_be_replaced = (
                        config_replaced or not isinstance(error, AtomicWriteError) or error.replaced
                    )
                    config_restored = not config_may_be_replaced
                    if config_may_be_replaced:
                        try:
                            _restore_config(config_fd, old_data)
                            config_restored = True
                        except DirectWssError:
                            rollback_failures.append("restore the previous gateway.env bytes")
                    rollback_failures.extend(
                        _restore_service(
                            before,
                            operation_attempted=service_operation_attempted,
                            config_restored=config_restored,
                        )
                    )
                    if rollback_failures:
                        raise DirectWssError(
                            "operation failed; restoration failed ("
                            + ", ".join(rollback_failures)
                            + "); gateway stop was attempted"
                        ) from None
                    if isinstance(error, (KeyboardInterrupt, SystemExit)):
                        raise DirectWssError(
                            "operation interrupted; previous configuration and service state restored"
                        ) from None
                    if isinstance(error, DirectWssError):
                        raise DirectWssError(
                            f"{error}; previous configuration and service state restored"
                        ) from None
                    raise DirectWssError(
                        "operation failed; previous configuration and service state restored"
                    ) from None
        finally:
            if lock_fd is not None:
                os.close(lock_fd)
            os.close(config_fd)


def _status_config(home_fd: int, uid: int) -> ConfigInspection:
    try:
        config_fd = _config_directory(home_fd, uid, create=False, private=False)
    except FileNotFoundError:
        return ConfigInspection("missing", "unavailable", "unavailable", None, None, False)
    except DirectWssError as error:
        return ConfigInspection(
            "not inspected", "unavailable", "unavailable", None, None, False, f"unsafe ({error})"
        )
    try:
        directory_value = stat.S_IMODE(os.fstat(config_fd).st_mode)
        directory_mode = f"{directory_value:04o} {'private' if directory_value == 0o700 else 'not private'}"
        try:
            data, info = _read_regular_file(config_fd, _CONFIG_NAME, uid, max_bytes=_MAX_CONFIG_BYTES)
        except FileNotFoundError:
            return ConfigInspection("missing", "unavailable", directory_mode, None, None, False)
        except DirectWssError as error:
            try:
                info = os.stat(_CONFIG_NAME, dir_fd=config_fd, follow_symlinks=False)
                mode = stat.S_IMODE(info.st_mode)
                mode_text = f"{mode:04o} {'private' if mode == 0o600 else 'not private'}"
            except OSError:
                mode_text = "unavailable"
            return ConfigInspection(
                "not inspected", mode_text, directory_mode, None, None, True, f"unsafe ({error})"
            )
        mode = stat.S_IMODE(info.st_mode)
        mode_text = f"{mode:04o} {'private' if mode == 0o600 else 'not private'}"
        try:
            digest = _parse_config(data)
        except DirectWssError:
            return ConfigInspection("invalid", mode_text, directory_mode, None, data, True)
        return ConfigInspection("valid", mode_text, directory_mode, digest, data, True)
    finally:
        os.close(config_fd)


def _status_service(home_fd: int, home: str) -> tuple[str, str, str]:
    enabled = "unknown"
    active = "unknown"
    policy = "unsupported"
    try:
        state = _service_preflight(home_fd, home)
        enabled = "yes" if state.enabled else "no"
        active = "yes" if state.active else "no"
        policy = "supported"
    except DirectWssError as error:
        policy = f"unsupported ({error})"
        try:
            shown = _systemctl("show", _UNIT, "--property=" + ",".join(_PROPERTIES))
        except DirectWssError:
            return enabled, active, policy
        if shown.returncode == 0:
            props = _property_map(shown.stdout)
            enabled_state = props.get("UnitFileState")
            active_state = props.get("ActiveState")
            if enabled_state in {"enabled", "disabled"}:
                enabled = "yes" if enabled_state == "enabled" else "no"
            if active_state in {"active", "inactive"}:
                active = "yes" if active_state == "active" else "no"
    return enabled, active, policy


def _status(stdout: IO[str]) -> None:
    _supported_platform()
    with _open_home() as (uid, home, home_fd):
        inspection = _status_config(home_fd, uid)
        enabled, active, policy = _status_service(home_fd, home)
        health = "healthy" if active == "yes" and _gateway_health() else "unavailable"
        stdout.write(f"gateway.env path: {inspection.path}\n")
        stdout.write(f"gateway.env syntax: {inspection.syntax}\n")
        stdout.write(f"gateway.env mode: {inspection.mode}\n")
        stdout.write(f"gateway.env directory mode: {inspection.directory_mode}\n")
        stdout.write(f"gateway service enabled: {enabled}\n")
        stdout.write(f"gateway service active: {active}\n")
        stdout.write(f"gateway unit policy: {policy}\n")
        stdout.write(f"gateway health: {health}\n")


def main(argv: list[str] | None = None) -> int:
    args = sys.argv[1:] if argv is None else argv
    if not (
        len(args) == 1
        and args[0] in {"setup", "rotate", "status"}
        or len(args) in (3, 4)
        and args[0] in {"setup", "rotate"}
        and args[1] == "--public-url"
        and (len(args) == 3 or args[3] == "--verify-via-loopback")
    ):
        with suppress(BaseException):
            print(
                "usage: imp-direct-wss {setup|rotate} [--public-url wss://HOST[:PORT]/state"
                " [--verify-via-loopback]] | status",
                file=sys.stderr,
            )
        return 2
    try:
        command = args[0]
        loopback = len(args) == 4
        public_url = _public_url(args[2], loopback) if len(args) > 2 else None
        if command == "status":
            _status(sys.stdout)
        else:
            _mutate(command, sys.stdout, public_url, loopback)
        return 0
    except DirectWssError as error:
        message = f"error: {error}"
    except KeyboardInterrupt:
        return 130
    except Exception:
        message = "error: Direct WSS operation failed"
    with suppress(BaseException):
        print(message, file=sys.stderr)
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
