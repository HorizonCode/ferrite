"""Synchronous client for the Ferrite process manager.

The client speaks the same length-prefixed JSON RPC protocol as the ``fe`` CLI
over ``<FERRITE_HOME>/rpc.sock`` and starts ``fe-daemon`` automatically when
nothing is listening.

    from ferrite import Ferrite

    with Ferrite() as fe:
        fe.start({"name": "api", "script": "./server.js", "instances": 2,
                  "exec_mode": "cluster"})
        for record in fe.list():
            print(record["id"], record["name"], record["status"])
"""

from __future__ import annotations

import json
import os
import socket
import threading
import time
from typing import Any, Dict, List, Optional, Sequence, Tuple, Union

from ._daemon import (
    FerriteDaemonError,
    socket_answers,
    spawn_daemon,
    wait_for_daemon,
)
from ._paths import FerritePathError, Paths
from ._protocol import FerriteProtocolError, read_frame, write_frame
from .events import EventStream

Target = Union[str, int, Sequence[Union[str, int]]]

__all__ = [
    "Ferrite",
    "FerriteError",
    "FerriteConnectionError",
    "FerriteDaemonError",
    "FerritePathError",
    "FerriteProtocolError",
    "EventStream",
]


class FerriteError(RuntimeError):
    """The daemon rejected a request (or the client could not talk to it)."""

    def __init__(
        self, message: str, warnings: Optional[Sequence[str]] = None
    ) -> None:
        super().__init__(message)
        self.warnings: List[str] = list(warnings or [])


class FerriteConnectionError(FerriteError):
    """The daemon socket is unreachable or closed mid-request."""


def _targets(targets: Target) -> List[str]:
    if isinstance(targets, (str, int)):
        return [str(targets)]
    return [str(target) for target in targets]


def _apps(apps: Union[Dict[str, Any], Sequence[Dict[str, Any]]]) -> List[Dict[str, Any]]:
    if isinstance(apps, dict):
        return [apps]
    if not apps:
        raise ValueError("start() needs at least one app definition")
    return list(apps)


class Ferrite:
    """A connection to one Ferrite daemon.

    :param home: Ferrite home directory. Defaults to ``FERRITE_HOME``, then
        ``PM2_HOME``, then ``~/.ferrite``.
    :param daemon_path: explicit path to the ``fe-daemon`` binary.
    :param timeout: socket timeout for regular requests, in seconds.
    :param autostart: spawn the daemon when no socket answers (default true).
    """

    def __init__(
        self,
        home: Optional[str] = None,
        daemon_path: Optional[str] = None,
        timeout: float = 30.0,
        autostart: bool = True,
    ) -> None:
        self.paths = Paths.resolve(home)
        self._daemon_path = daemon_path
        self._timeout = timeout
        self._autostart = autostart
        self._sock: Optional[socket.socket] = None
        self._lock = threading.RLock()
        self._next_id = 0
        self._streams: List[EventStream] = []

    # -- connection ----------------------------------------------------
    @property
    def home(self) -> str:
        return str(self.paths.home)

    @property
    def connected(self) -> bool:
        return self._sock is not None

    def connect(self) -> "Ferrite":
        """Connect, starting the daemon if needed."""
        with self._lock:
            if self._sock is not None:
                return self
            if not socket_answers(self.paths):
                if not self._autostart:
                    raise FerriteConnectionError(
                        "the ferrite daemon is not running (autostart is off)"
                    )
                spawn_daemon(self.paths, self._daemon_path)
                wait_for_daemon(self.paths)
            sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            sock.settimeout(self._timeout)
            try:
                sock.connect(str(self.paths.rpc_socket))
            except OSError as error:
                sock.close()
                raise FerriteConnectionError(
                    "cannot connect to %s: %s" % (self.paths.rpc_socket, error)
                )
            self._sock = sock
            return self

    def close(self) -> None:
        """Close the connection and every event stream it created."""
        with self._lock:
            for stream in list(self._streams):
                try:
                    stream.close()
                except Exception:  # pragma: no cover - best effort
                    pass
            self._streams.clear()
            if self._sock is not None:
                try:
                    self._sock.close()
                except OSError:
                    pass
                self._sock = None

    def _drop(self) -> None:
        if self._sock is not None:
            try:
                self._sock.close()
            except OSError:
                pass
            self._sock = None

    def __enter__(self) -> "Ferrite":
        return self.connect()

    def __exit__(self, *exc_info: Any) -> None:
        self.close()

    def __del__(self) -> None:
        try:
            self.close()
        except Exception:  # pragma: no cover - interpreter shutdown
            pass

    # -- raw protocol --------------------------------------------------
    def request(self, command: Dict[str, Any]) -> Tuple[Dict[str, Any], List[str]]:
        """Send one command and return ``(reply, warnings)``.

        Raises :class:`FerriteError` when the daemon reports a failure.
        """
        with self._lock:
            self.connect()
            if self._sock is None:  # pragma: no cover - connect() raises first
                raise FerriteConnectionError("not connected")
            self._next_id += 1
            request_id = self._next_id
            try:
                write_frame(self._sock, {"id": request_id, "cmd": command})
                response = read_frame(self._sock)
            except (OSError, FerriteProtocolError) as error:
                self._drop()
                raise FerriteConnectionError("request failed: %s" % error)
            if response is None:
                self._drop()
                raise FerriteConnectionError(
                    "the ferrite daemon closed the connection"
                )
            warnings = list(response.get("warnings") or [])
            if not response.get("ok"):
                raise FerriteError(
                    response.get("error")
                    or "the ferrite daemon reported an error",
                    warnings,
                )
            return response.get("reply") or {"type": "ok"}, warnings

    def _records(self, command: Dict[str, Any]) -> List[Dict[str, Any]]:
        reply, warnings = self.request(command)
        if reply.get("type") != "records":
            raise FerriteError(
                "unexpected daemon reply: %r" % (reply.get("type")), warnings
            )
        return list(reply.get("records") or [])

    def _text(self, command: Dict[str, Any]) -> str:
        reply, _ = self.request(command)
        return str(reply.get("text") or "")

    # -- inspection ----------------------------------------------------
    def ping(self) -> Dict[str, Any]:
        reply, _ = self.request({"type": "ping"})
        return reply

    def info(self) -> Dict[str, Any]:
        reply, _ = self.request({"type": "info"})
        return dict(reply.get("value") or {})

    def list(self, include_modules: bool = False) -> List[Dict[str, Any]]:
        """Return every managed process."""
        return self._records(
            {"type": "list", "include_modules": include_modules}
        )

    def describe(self, targets: Target) -> List[Dict[str, Any]]:
        """Return the full record for the selected processes."""
        return self._records({"type": "describe", "targets": _targets(targets)})

    def env(self, targets: Target) -> Dict[str, Any]:
        """Return the environment of one app (or a map of name -> env)."""
        reply, _ = self.request({"type": "env", "targets": _targets(targets)})
        value = dict(reply.get("value") or {})
        # One app prints its environment directly, like `fe env`.
        if len(value) == 1:
            inner = next(iter(value.values()))
            if isinstance(inner, dict):
                return dict(inner)
        return value

    def wait_for(
        self,
        name: str,
        status: Union[str, Sequence[str]] = "online",
        timeout: float = 15.0,
        interval: float = 0.1,
    ) -> Dict[str, Any]:
        """Poll until ``name`` reaches ``status`` and return its record."""
        wanted = [status] if isinstance(status, str) else list(status)
        deadline = time.monotonic() + timeout
        last: Optional[Dict[str, Any]] = None
        while time.monotonic() < deadline:
            for record in self.list(include_modules=True):
                if record.get("name") == name:
                    last = record
                    if record.get("status") in wanted:
                        return record
            time.sleep(interval)
        raise FerriteError(
            "timed out waiting for `%s` to reach %s (last status: %s)"
            % (name, "/".join(wanted), last.get("status") if last else "missing")
        )

    # -- lifecycle -----------------------------------------------------
    def start(
        self,
        apps: Union[Dict[str, Any], Sequence[Dict[str, Any]]],
        env: Optional[str] = None,
        only: Optional[Sequence[str]] = None,
        force: bool = False,
    ) -> List[Dict[str, Any]]:
        """Start one or more apps and return their records."""
        return self._records(
            {
                "type": "start",
                "apps": _apps(apps),
                "env": env,
                "only": list(only or []),
                "force": force,
            }
        )

    def stop(self, targets: Target) -> List[str]:
        _, warnings = self.request(
            {"type": "stop", "targets": _targets(targets)}
        )
        return warnings

    def restart(
        self, targets: Target, update_env: bool = False
    ) -> List[str]:
        """Restart processes.

        ``update_env`` sends this process's environment so the restarted app
        sees it (like ``fe restart --update-env``).
        """
        command: Dict[str, Any] = {
            "type": "restart",
            "targets": _targets(targets),
        }
        if update_env:
            command["env"] = dict(os.environ)
        _, warnings = self.request(command)
        return warnings

    def reload(self, targets: Target, graceful: bool = False) -> List[str]:
        _, warnings = self.request(
            {
                "type": "reload",
                "targets": _targets(targets),
                "graceful": graceful,
            }
        )
        return warnings

    def delete(self, targets: Target) -> List[str]:
        _, warnings = self.request(
            {"type": "delete", "targets": _targets(targets)}
        )
        return warnings

    def scale(self, name: str, instances: Union[int, str]) -> str:
        """Scale a cluster app, e.g. ``scale("api", "+2")``."""
        return self._text({"type": "scale", "name": name, "spec": str(instances)})

    def reset(self, targets: Target) -> None:
        self.request({"type": "reset", "targets": _targets(targets)})

    def save(self) -> str:
        """Persist the process list to ``dump.ferrite``."""
        return self._text({"type": "save"})

    def resurrect(self, force: bool = False) -> str:
        """Restore the saved process list."""
        return self._text({"type": "resurrect", "force": force})

    def flush(self, targets: Optional[Target] = None) -> None:
        """Truncate log files (all apps when no target is given)."""
        self.request(
            {"type": "flush", "targets": _targets(targets) if targets else []}
        )

    def reload_logs(self) -> None:
        """Reopen log files, e.g. after external rotation."""
        self.request({"type": "reload_logs"})

    def kill(self) -> None:
        """Stop every app and shut the daemon down."""
        self.request({"type": "kill"})
        self._drop()

    # -- signals and messaging ----------------------------------------
    def send_signal(self, signal: str, targets: Target) -> None:
        self.request(
            {"type": "send_signal", "signal": signal, "targets": _targets(targets)}
        )

    def send(self, target: Union[str, int], message: str) -> None:
        """Write one line to an app's stdin."""
        self.request(
            {"type": "send", "targets": _targets(target), "message": message}
        )

    def trigger(
        self, target: Union[str, int], action: str, params: Any = None
    ) -> Any:
        """Invoke a custom action on a Node app and return its reply."""
        reply, _ = self.request(
            {
                "type": "trigger",
                "targets": _targets(target),
                "action": action,
                "params": params,
            }
        )
        text = str(reply.get("text") or "")
        try:
            return json.loads(text)
        except ValueError:
            return text

    # -- events --------------------------------------------------------
    def subscribe(
        self,
        names: Optional[Sequence[str]] = None,
        ids: Optional[Sequence[int]] = None,
        process: bool = True,
        out: bool = True,
        err: bool = True,
        msg: bool = True,
        timeout: Optional[float] = 30.0,
    ) -> EventStream:
        """Open an event stream filtered by name and/or id.

        ``process`` toggles lifecycle events, ``out``/``err`` toggle log
        events and ``msg`` toggles IPC messages. Pass empty ``names`` and
        ``ids`` (the default) for everything.
        """
        self.connect()
        stream = EventStream(
            self.paths,
            ids=ids,
            names=names,
            process=process,
            out=out,
            err=err,
            msg=msg,
            timeout=timeout,
        )
        self._streams.append(stream)
        return stream

    def logs(
        self,
        targets: Optional[Target] = None,
        timeout: Optional[float] = 30.0,
    ) -> EventStream:
        """Open a stream of log lines for the given targets."""
        names: List[str] = []
        ids: List[int] = []
        for token in _targets(targets) if targets is not None else []:
            if token.isdigit():
                ids.append(int(token))
            else:
                names.append(token)
        return self.subscribe(
            names=names, ids=ids, process=False, msg=False, timeout=timeout
        )
