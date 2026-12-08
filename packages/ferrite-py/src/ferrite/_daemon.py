"""Starting the background daemon when no socket answers."""

from __future__ import annotations

import os
import shutil
import socket
import subprocess
import time
from pathlib import Path
from typing import Optional

from ._paths import Paths

ENV_DAEMON = "FERRITE_DAEMON_BIN"
ENV_DAEMON_FALLBACK = "FERRITE_DAEMON"

# Keep references to spawned daemons so their Popen objects are not garbage
# collected (and warned about) while the process is still running.
_SPAWNED: "list[subprocess.Popen[bytes]]" = []


class FerriteDaemonError(RuntimeError):
    """The daemon could not be found or started."""


def find_daemon(explicit: Optional[str] = None) -> str:
    """Locate ``fe-daemon``.

    Order: explicit argument, ``FERRITE_DAEMON_BIN``, ``FERRITE_DAEMON``,
    a sibling of the ``fe`` binary on ``PATH``, then ``fe-daemon`` on ``PATH``.
    """
    if explicit:
        path = Path(explicit).expanduser()
        if path.is_file():
            return str(path)
        raise FerriteDaemonError("daemon binary %s does not exist" % path)

    for key in (ENV_DAEMON, ENV_DAEMON_FALLBACK):
        value = os.environ.get(key)
        if value and Path(value).is_file():
            return value

    fe = shutil.which("fe")
    if fe:
        candidate = Path(fe).parent / "fe-daemon"
        if candidate.is_file():
            return str(candidate)

    found = shutil.which("fe-daemon")
    if found:
        return found

    raise FerriteDaemonError(
        "cannot find the `fe-daemon` binary next to `fe` or on PATH; "
        "reinstall Ferrite or set FERRITE_DAEMON_BIN"
    )


def socket_answers(paths: Paths, timeout: float = 0.2) -> bool:
    sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    sock.settimeout(timeout)
    try:
        sock.connect(str(paths.rpc_socket))
        return True
    except OSError:
        return False
    finally:
        sock.close()


def spawn_daemon(paths: Paths, daemon_path: Optional[str] = None) -> None:
    """Start the daemon detached with its output going to the daemon log."""
    binary = find_daemon(daemon_path)
    paths.ensure()
    log = open(paths.daemon_log, "ab", buffering=0)
    try:
        child = subprocess.Popen(
            [binary],
            stdin=subprocess.DEVNULL,
            stdout=log,
            stderr=subprocess.STDOUT,
            start_new_session=True,
            close_fds=True,
        )
        _SPAWNED[:] = [proc for proc in _SPAWNED if proc.poll() is None]
        _SPAWNED.append(child)
    except OSError as error:
        raise FerriteDaemonError("cannot start %s: %s" % (binary, error))
    finally:
        log.close()


def wait_for_daemon(paths: Paths, timeout: float = 10.0) -> None:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if socket_answers(paths):
            return
        time.sleep(0.02)
    raise FerriteDaemonError(
        "the ferrite daemon did not start; see %s" % paths.daemon_log
    )
