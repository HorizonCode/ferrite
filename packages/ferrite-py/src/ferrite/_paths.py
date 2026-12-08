"""Filesystem layout of the Ferrite home directory.

Mirrors ``ferrite-proto::paths`` so the SDK talks to the same sockets as the
``fe`` CLI. Unix socket paths are limited to about 104 bytes; the Rust
implementation moves the sockets into the temp directory when the home path is
too deep. That fallback hashes the path with Rust's ``DefaultHasher``, which is
not reproducible here, so the SDK refuses such homes with a clear error instead
of connecting to the wrong socket.
"""

from __future__ import annotations

import os
from dataclasses import dataclass
from pathlib import Path
from typing import Optional

DEFAULT_DIR = ".ferrite"
ENV_HOME = "FERRITE_HOME"
ENV_HOME_FALLBACK = "PM2_HOME"

#: Longest home directory whose sockets still fit in ``SUN_LEN``.
MAX_HOME_LEN = 90


class FerritePathError(ValueError):
    """Raised when the home directory cannot be addressed by the SDK."""


def resolve_home(home: Optional[str] = None) -> Path:
    """Resolve the Ferrite home directory.

    An explicit argument wins; otherwise ``FERRITE_HOME``, then ``PM2_HOME``,
    then ``~/.ferrite``.
    """
    if home:
        return Path(home).expanduser()
    for key in (ENV_HOME, ENV_HOME_FALLBACK):
        value = os.environ.get(key)
        if value:
            return Path(value).expanduser()
    return Path.home() / DEFAULT_DIR


@dataclass(frozen=True)
class Paths:
    """Paths inside one Ferrite home."""

    home: Path

    @classmethod
    def resolve(cls, home: Optional[str] = None) -> "Paths":
        return cls(resolve_home(home))

    def _socket(self, name: str) -> Path:
        text = str(self.home)
        if len(text) > MAX_HOME_LEN:
            raise FerritePathError(
                "the Ferrite home %r is too long for Unix sockets; use a "
                "shorter FERRITE_HOME for SDK access" % text
            )
        return self.home / name

    @property
    def rpc_socket(self) -> Path:
        return self._socket("rpc.sock")

    @property
    def pub_socket(self) -> Path:
        return self._socket("pub.sock")

    @property
    def daemon_log(self) -> Path:
        return self.home / "ferrite.log"

    @property
    def pid_file(self) -> Path:
        return self.home / "ferrite.pid"

    @property
    def dump_file(self) -> Path:
        return self.home / "dump.ferrite"

    @property
    def config_file(self) -> Path:
        return self.home / "config"

    @property
    def logs_dir(self) -> Path:
        return self.home / "logs"

    def ensure(self) -> None:
        self.home.mkdir(parents=True, exist_ok=True)
        self.logs_dir.mkdir(parents=True, exist_ok=True)
        (self.home / "pids").mkdir(parents=True, exist_ok=True)
        (self.home / "modules").mkdir(parents=True, exist_ok=True)
