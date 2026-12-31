"""Python helpers for catiakit, a reader of CATIA V5 files.

``read_transfer`` runs the ``catiakit`` command line and returns the transfer
document of a part: the bodies a geometric kernel can build. ``catiakit.occt``
builds Open CASCADE solids from that document and needs the ``occt`` extra.
"""
import json
import subprocess

__version__ = "0.1.0a1"
__all__ = ["TransferError", "read_transfer"]

ROUTES = ("auto", "references", "derivation")


class TransferError(RuntimeError):
    """The command line returned no transfer document."""

    def __init__(self, message, diagnostics=()):
        super().__init__(message)
        #: Diagnostics of the parse report, as written by the command line.
        self.diagnostics = list(diagnostics)


def read_transfer(path, *, executable="catiakit", route="auto", timeout=None):
    """Transfer document of the part at ``path``.

    ``executable`` is the ``catiakit`` command line. ``route`` restricts the
    source of the bodies: ``"references"`` to the records that the face and
    loop records reference, ``"derivation"`` to completed strict derivations;
    ``"auto"`` takes referenced records where they cover the boundary.

    The document lists ``bodies`` and, under ``skipped``, each population
    that has no body with the reason for each route. Raises
    :class:`TransferError` when the input is rejected.
    """
    if route not in ROUTES:
        raise ValueError(f"route must be one of {ROUTES}")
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
