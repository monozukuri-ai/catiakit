"""Checks of ``catiakit.read_transfer``; they need no geometric kernel.

Run with ``python3 -m unittest discover -s python/tests -t python``. The test
against the real command line uses ``CATIAKIT_CLI`` or a build under
``target`` and is skipped without one.
"""
import json
import os
import tempfile
import unittest
from pathlib import Path

import catiakit

from .bodies import FIXTURES, ROOT, command_line as built_command_line


def close(a, b):
    """Equal up to the last digits of a number, which follow the platform."""
    if isinstance(a, bool) or isinstance(b, bool):
        return a == b
    if isinstance(a, (int, float)) and isinstance(b, (int, float)):
        return abs(a - b) <= 1.0e-9 * max(1.0, abs(a), abs(b))
    if isinstance(a, list) and isinstance(b, list):
        return len(a) == len(b) and all(close(x, y) for x, y in zip(a, b))
    if isinstance(a, dict) and isinstance(b, dict):
        return a.keys() == b.keys() and all(close(a[key], b[key]) for key in a)
    return a == b


@unittest.skipIf(os.name == "nt", "the stand-in command line is a shell script")
class StandIn(unittest.TestCase):
    """``read_transfer`` against a script that answers like the command line."""

    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.directory = Path(directory.name)

    def command(self, stdout, status=0, stderr=""):
        (self.directory / "stdout").write_text(stdout)
        path = self.directory / "catiakit"
        path.write_text(
            "#!/bin/sh\n"
            f"printf '%s\\n' \"$@\" > '{self.directory}/arguments'\n"
            f"cat '{self.directory}/stdout'\n"
            f"printf '%s' '{stderr}' >&2\n"
            f"exit {status}\n"
        )
        path.chmod(0o755)
        return str(path)

    def test_document_is_the_value_of_the_report(self):
        document = {"schema": 1, "bodies": [], "skipped": []}
        executable = self.command(json.dumps({"value": document, "report": {"status": "partial"}}))
        self.assertEqual(catiakit.read_transfer("part.CATPart", executable=executable, route="references"), document)
        arguments = (self.directory / "arguments").read_text().split("\n")[:-1]
        self.assertEqual(arguments, ["transfer", "part.CATPart", "--json", "--route", "references"])

    def test_rejected_input_raises_with_its_diagnostics(self):
        diagnostics = [
            {"code": "format.unsupported", "severity": "error", "message": "input does not have a recognized signature"},
            {"code": "note", "severity": "warning", "message": "not an error"},
        ]
        executable = self.command(json.dumps({"value": None, "report": {"status": "rejected", "diagnostics": diagnostics}}), status=1)
        with self.assertRaises(catiakit.TransferError) as raised:
            catiakit.read_transfer("part.CATPart", executable=executable)
        self.assertEqual(str(raised.exception), "input does not have a recognized signature")
        self.assertEqual(raised.exception.diagnostics, diagnostics)

    def test_missing_report_raises_with_the_exit_status(self):
        executable = self.command("", status=3, stderr="boom")
        with self.assertRaises(catiakit.TransferError) as raised:
            catiakit.read_transfer("part.CATPart", executable=executable)
        self.assertIn("exit status 3", str(raised.exception))
        self.assertIn("boom", str(raised.exception))


class Arguments(unittest.TestCase):
    def test_missing_command_line_raises(self):
        with self.assertRaises(catiakit.TransferError) as raised:
            catiakit.read_transfer("part.CATPart", executable=str(ROOT / "no-such-directory" / "catiakit"))
        self.assertIn("not found", str(raised.exception))

    def test_unknown_route_is_refused(self):
        with self.assertRaises(ValueError):
            catiakit.read_transfer("part.CATPart", route="fastest")


@unittest.skipIf(built_command_line() is None, "needs a built catiakit command line")
class CommandLine(unittest.TestCase):
    def test_fixture_gives_the_stored_document(self):
        document = catiakit.read_transfer(FIXTURES / "box.cfv2", executable=built_command_line())
        stored = json.loads((Path(__file__).resolve().parent / "documents" / "box.json").read_text())
        self.assertTrue(close(document, stored))
        self.assertFalse(close(document, {**stored, "schema": stored["schema"] + 1}))

    def test_route_restricts_the_bodies(self):
        document = catiakit.read_transfer(FIXTURES / "box.cfv2", executable=built_command_line(), route="references")
        self.assertEqual(document["bodies"], [])
        self.assertEqual(document["skipped"][0]["derivation"], "the native-reference route was requested")

    def test_missing_input_raises(self):
        with self.assertRaises(catiakit.TransferError) as raised:
            catiakit.read_transfer(FIXTURES / "no-such-file.cfv2", executable=built_command_line())
        self.assertEqual([d["code"] for d in raised.exception.diagnostics], ["io.open_failed"])


if __name__ == "__main__":
    unittest.main()
