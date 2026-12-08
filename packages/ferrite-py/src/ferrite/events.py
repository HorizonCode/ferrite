"""Live events from ``pub.sock``.

The daemon writes newline-delimited JSON after the subscription frame. A
background thread parses events into a queue so callers can simply iterate.
"""

from __future__ import annotations

import json
import queue
import socket
import threading
from typing import Any, Dict, Iterator, List, Optional, Sequence

from ._paths import Paths
from ._protocol import FerriteProtocolError, write_frame


def _subscription(
    ids: Optional[Sequence[int]],
    names: Optional[Sequence[str]],
    process: bool,
    out: bool,
    err: bool,
    msg: bool,
) -> Dict[str, Any]:
    return {
        "ids": list(ids or []),
        "names": list(names or []),
        "process": process,
        "out": out,
        "err": err,
        "msg": msg,
    }


class EventStream:
    """Iterator of daemon events.

    ``for event in stream`` yields dictionaries with a ``channel`` key:
    ``process``, ``log_out``, ``log_err``, ``msg`` or ``daemon``.

    The stream is closed automatically when the daemon goes away or the
    object is used as a context manager and exits.
    """

    def __init__(
        self,
        paths: Paths,
        ids: Optional[Sequence[int]] = None,
        names: Optional[Sequence[str]] = None,
        process: bool = True,
        out: bool = True,
        err: bool = True,
        msg: bool = True,
        timeout: Optional[float] = 30.0,
    ) -> None:
        self._queue: "queue.Queue[Optional[Dict[str, Any]]]" = queue.Queue()
        self._closed = threading.Event()
        self._sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self._sock.settimeout(timeout)
        self._sock.connect(str(paths.pub_socket))
        write_frame(
            self._sock,
            _subscription(ids, names, process, out, err, msg),
        )
        self._sock.settimeout(None)
        self._thread = threading.Thread(
            target=self._pump, name="ferrite-events", daemon=True
        )
        self._thread.start()

    def _pump(self) -> None:
        buffer = b""
        try:
            while not self._closed.is_set():
                chunk = self._sock.recv(65536)
                if not chunk:
                    break
                buffer += chunk
                while b"\n" in buffer:
                    line, buffer = buffer.split(b"\n", 1)
                    line = line.strip()
                    if not line:
                        continue
                    try:
                        event = json.loads(line.decode("utf-8"))
                    except (UnicodeDecodeError, ValueError):
                        continue
                    if isinstance(event, dict):
                        self._queue.put(event)
        except OSError:
            pass
        finally:
            self._queue.put(None)

    def __iter__(self) -> Iterator[Dict[str, Any]]:
        while True:
            event = self._queue.get()
            if event is None:
                return
            yield event

    def next_event(self, timeout: Optional[float] = None) -> Optional[Dict[str, Any]]:
        """Return the next event, or ``None`` when the stream has ended."""
        try:
            event = self._queue.get(timeout=timeout)
        except queue.Empty:
            raise TimeoutError("no event arrived before the timeout")
        return event

    def logs(self) -> Iterator[Dict[str, Any]]:
        """Yield only log events (``log_out`` / ``log_err``)."""
        for event in self:
            if event.get("channel") in ("log_out", "log_err"):
                yield event

    def close(self) -> None:
        if self._closed.is_set():
            return
        self._closed.set()
        try:
            self._sock.shutdown(socket.SHUT_RDWR)
        except OSError:
            pass
        self._sock.close()

    @property
    def closed(self) -> bool:
        return self._closed.is_set()

    def __enter__(self) -> "EventStream":
        return self

    def __exit__(self, *exc_info: Any) -> None:
        self.close()

    def __del__(self) -> None:
        try:
            self.close()
        except Exception:  # pragma: no cover - interpreter shutdown
            pass


__all__ = ["EventStream", "FerriteProtocolError", "List"]
