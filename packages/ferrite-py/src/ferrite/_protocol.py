"""Wire protocol: u32 big-endian length prefix followed by UTF-8 JSON."""

from __future__ import annotations

import json
import socket
import struct
from typing import Any, Dict, Optional

MAX_FRAME = 64 * 1024 * 1024
_LENGTH = struct.Struct(">I")


class FerriteProtocolError(RuntimeError):
    """The daemon sent something that is not a valid frame."""


def encode_frame(payload: Any) -> bytes:
    body = json.dumps(payload, separators=(",", ":")).encode("utf-8")
    if len(body) > MAX_FRAME:
        raise FerriteProtocolError("frame exceeds the 64 MiB limit")
    return _LENGTH.pack(len(body)) + body


def recv_exact(sock: socket.socket, size: int) -> Optional[bytes]:
    """Read exactly ``size`` bytes, or return ``None`` on a clean EOF."""
    chunks = []
    remaining = size
    while remaining:
        chunk = sock.recv(remaining)
        if not chunk:
            if remaining == size:
                return None
            raise FerriteProtocolError("connection closed mid-frame")
        chunks.append(chunk)
        remaining -= len(chunk)
    return b"".join(chunks)


def read_frame(sock: socket.socket) -> Optional[Dict[str, Any]]:
    header = recv_exact(sock, 4)
    if header is None:
        return None
    (length,) = _LENGTH.unpack(header)
    if length > MAX_FRAME:
        raise FerriteProtocolError("daemon frame exceeds the 64 MiB limit")
    body = recv_exact(sock, length)
    if body is None:
        return None
    try:
        value = json.loads(body.decode("utf-8"))
    except (UnicodeDecodeError, ValueError) as error:
        raise FerriteProtocolError("daemon sent invalid JSON: %s" % error)
    if not isinstance(value, dict):
        raise FerriteProtocolError("daemon sent a non-object frame")
    return value


def write_frame(sock: socket.socket, payload: Any) -> None:
    sock.sendall(encode_frame(payload))
