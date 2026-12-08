"""End-to-end tests for the Python client against a real fe-daemon."""

from __future__ import annotations

import os
import shutil
import sys
import tempfile
import time
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "src"))

from ferrite import (  # noqa: E402
    EventStream,
    Ferrite,
    FerriteConnectionError,
    FerriteError,
)

REPO = Path(__file__).resolve().parents[3]
DAEMON = REPO / "target" / "debug" / "fe-daemon"


def wait_until(predicate, timeout: float = 5.0) -> bool:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if predicate():
            return True
        time.sleep(0.05)
    return predicate()


def setUpModule() -> None:
    if not DAEMON.is_file():
        raise unittest.SkipTest(
            "build the workspace first: cargo build --workspace"
        )
    os.environ["FERRITE_DAEMON_BIN"] = str(DAEMON)


class FerriteTestCase(unittest.TestCase):
    def setUp(self) -> None:
        self.home = Path(tempfile.mkdtemp(prefix="ferrite-py-"))
        self.work = self.home / "app"
        self.work.mkdir()
        os.environ["FERRITE_HOME"] = str(self.home)
        self.fe = Ferrite(timeout=20.0)

    def tearDown(self) -> None:
        try:
            self.fe.kill()
        except Exception:
            pass
        self.fe.close()
        shutil.rmtree(self.home, ignore_errors=True)

    def script(self, name: str, body: str) -> str:
        path = self.work / name
        path.write_text("#!/bin/bash\n" + body + "\n")
        path.chmod(0o755)
        return str(path)

    def test_autostart_ping_and_info(self) -> None:
        self.assertFalse((self.home / "rpc.sock").exists())
        pong = self.fe.ping()
        self.assertEqual(pong["type"], "pong")
        self.assertTrue((self.home / "rpc.sock").exists())
        info = self.fe.info()
        self.assertEqual(info["version"], "0.1.0")
        self.assertEqual(info["home"], str(self.home))

    def test_lifecycle(self) -> None:
        worker = self.script("sleeper.sh", "while true; do sleep 1; done")
        records = self.fe.start({"name": "worker", "script": worker})
        self.assertEqual([r["name"] for r in records], ["worker"])
        record = self.fe.wait_for("worker")
        self.assertEqual(record["status"], "online")
        self.assertIsInstance(record["pid"], int)
        self.assertTrue(record["out_log_path"].endswith("worker-out.log"))

        described = self.fe.describe("worker")
        self.assertEqual(described[0]["script"], worker)
        self.assertEqual(described[0]["exec_mode"], "fork")

        env = self.fe.env("worker")
        self.assertEqual(env["FERRITE_HOME"], str(self.home))
        self.assertEqual(env["pm_id"], "0")

        self.fe.restart("worker")
        self.assertGreaterEqual(self.fe.wait_for("worker")["restart_count"], 1)

        self.fe.stop("worker")
        self.assertEqual(self.fe.wait_for("worker", "stopped")["status"], "stopped")

        self.fe.delete("worker")
        self.assertEqual(self.fe.list(), [])

    def test_multiple_targets_and_errors(self) -> None:
        one = self.script("one.sh", "while true; do sleep 1; done")
        self.fe.start(
            [
                {"name": "one", "script": one},
                {"name": "two", "script": one},
            ]
        )
        self.fe.wait_for("one")
        self.fe.wait_for("two")
        ids = [r["id"] for r in self.fe.list()]
        self.assertEqual(ids, [0, 1])

        self.fe.stop("all")
        self.assertEqual(self.fe.wait_for("one", "stopped")["status"], "stopped")

        with self.assertRaises(FerriteError) as caught:
            self.fe.stop("missing")
        self.assertIn("missing", str(caught.exception))

    def test_logs_stream(self) -> None:
        talker = self.script(
            "talker.sh",
            'while true; do echo "line-$RANDOM"; sleep 0.1; done',
        )
        self.fe.start({"name": "talker", "script": talker})
        self.fe.wait_for("talker")

        stream = self.fe.logs("talker", timeout=5.0)
        self.assertIsInstance(stream, EventStream)
        lines = []
        try:
            deadline = time.monotonic() + 10
            while len(lines) < 2 and time.monotonic() < deadline:
                try:
                    event = stream.next_event(timeout=2.0)
                except TimeoutError:
                    break
                if event is None:
                    break
                if event.get("channel") == "log_out":
                    lines.append(event["line"])
        finally:
            stream.close()
        self.assertEqual(len(lines), 2, "expected two log lines")
        self.assertTrue(all(line.startswith("line-") for line in lines))

    def test_process_events(self) -> None:
        worker = self.script("worker.sh", "while true; do sleep 1; done")
        stream = self.fe.subscribe(timeout=5.0)
        try:
            self.fe.start({"name": "watcher", "script": worker})
            events = []
            deadline = time.monotonic() + 8
            while time.monotonic() < deadline:
                try:
                    event = stream.next_event(timeout=2.0)
                except TimeoutError:
                    break
                if event is None:
                    break
                events.append(event)
                if (
                    event.get("channel") == "process"
                    and event.get("event") == "online"
                ):
                    break
            self.assertTrue(
                any(e.get("event") == "online" for e in events), events
            )
        finally:
            stream.close()

    def test_save_resurrect_and_kill(self) -> None:
        keeper = self.script("keep.sh", "while true; do sleep 1; done")
        self.fe.start({"name": "keeper", "script": keeper})
        self.fe.wait_for("keeper")
        self.assertIn("saved", self.fe.save())
        self.assertIn("resurrected", self.fe.resurrect())
        self.assertGreaterEqual(len(self.fe.list()), 1)

        self.fe.kill()
        self.assertTrue(
            wait_until(lambda: not (self.home / "rpc.sock").exists()),
            "the daemon socket was not removed",
        )

    def test_no_autostart(self) -> None:
        client = Ferrite(autostart=False)
        try:
            with self.assertRaises(FerriteConnectionError):
                client.ping()
        finally:
            client.close()

    def test_trigger_requires_node_app(self) -> None:
        plain = self.script("plain.sh", "while true; do sleep 1; done")
        self.fe.start({"name": "plain", "script": plain})
        self.fe.wait_for("plain")
        with self.assertRaises(FerriteError) as caught:
            self.fe.trigger("plain", "ping")
        self.assertIn("wrapper", str(caught.exception).lower())


if __name__ == "__main__":
    unittest.main()
