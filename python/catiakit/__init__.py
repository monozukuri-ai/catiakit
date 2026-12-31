"""Python helpers for catiakit, a reader of CATIA V5 files.

``read_transfer`` runs the ``catiakit`` command line and returns the transfer
document of a part: the bodies a geometric kernel can build. ``catiakit.occt``
builds Open CASCADE solids from that document and needs the ``occt`` extra.
"""
import json
import os
import subprocess
from importlib import metadata

__version__ = "0.1.0a1"
__all__ = ["TransferError", "read_transfer"]

ROUTES = ("auto", "references", "derivation")


class TransferError(RuntimeError):
    """The command line returned no transfer document."""

    def __init__(self, message, diagnostics=()):
        super().__init__(message)
        #: Diagnostics of the parse report, as written by the command line.
        self.diagnostics = list(diagnostics)


def _default_executable():
    """Find the wheel's script even when its environment is not on PATH."""
    name = "catiakit.exe" if os.name == "nt" else "catiakit"
    try:
        dist = metadata.distribution("catiakit")
    except metadata.PackageNotFoundError:
        # A source checkout can use a separately installed CLI.
        return "catiakit"
    # pip --target moves the scripts directory alongside the package without
    # updating RECORD. The home scheme uses bin even on Windows.
    script_dirs = ("bin", "Scripts") if os.name == "nt" else ("bin",)
    for scripts in script_dirs:
        relocated = dist.locate_file(f"{scripts}/{name}")
        if relocated.is_file():
            return str(relocated)
    for entry in dist.files or ():
        if entry.name == name and entry.locate().is_file():
            return str(entry.locate())
    return "catiakit"


def read_transfer(path, *, executable=None, route="auto", timeout=None):
    """Transfer document of the part at ``path``.

    ``executable`` overrides the command line installed with the package.
    ``route="references"`` takes the records that the face and loop records
    reference. ``"derivation"`` takes completed strict derivations and
    ``"auto"`` uses referenced records where they cover the boundary.

    The document lists ``bodies`` and, under ``skipped``, each population
    that has no body with the reason for each route. Raises
    :class:`TransferError` when the input is rejected.
    """
    if route not in ROUTES:
        raise ValueError(f"route must be one of {ROUTES}")
    if executable is None:
        executable = _default_executable()
    try:
        done = subprocess.run(
            [executable, "transfer", str(path), "--json", "--route", route],
            capture_output=True,
            timeout=timeout,
            check=False,
        )
    except FileNotFoundError as error:
        raise TransferError(f"the catiakit command line was not found: {executable}") from error
    try:
        outcome = json.loads(done.stdout)
    except ValueError as error:
        detail = done.stderr.decode(errors="replace").strip()
        raise TransferError(f"the command line wrote no report (exit status {done.returncode}): {detail}") from error
    value = outcome.get("value")
    if value is None:
        diagnostics = (outcome.get("report") or {}).get("diagnostics") or []
        errors = [d.get("message", d.get("code", "")) for d in diagnostics if d.get("severity") == "error"]
        raise TransferError("; ".join(errors) or "the input has no transfer document", diagnostics)
    return value
