"""Python client for the Ferrite process manager.

    from ferrite import Ferrite

    with Ferrite() as fe:
        fe.start({"name": "worker", "script": "./worker.py"})
        print(fe.list())

The client uses only the standard library, speaks the daemon's Unix-socket RPC
protocol directly, and starts ``fe-daemon`` on demand.
"""

from ._daemon import FerriteDaemonError
from ._paths import FerritePathError, Paths
from ._protocol import FerriteProtocolError
from .client import Ferrite, FerriteConnectionError, FerriteError
from .events import EventStream

__version__ = "0.1.0"

__all__ = [
    "Ferrite",
    "EventStream",
    "Paths",
    "FerriteError",
    "FerriteConnectionError",
    "FerriteDaemonError",
    "FerritePathError",
    "FerriteProtocolError",
    "__version__",
]
