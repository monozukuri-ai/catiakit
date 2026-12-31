"""Exercise both release checks without contacting PyPI."""

import hashlib
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
from urllib.error import URLError

import check_pypi


@patch("check_pypi.time.sleep")
@patch("check_pypi.fetch")
class RegistryChecks(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.dist = Path(directory.name)
        self.files = {}
        for name in ("catiakit-0.1.0a1.tar.gz", "catiakit-0.1.0a1-py3-none-win_amd64.whl"):
            (self.dist / name).write_bytes(name.encode())
            self.files[name] = hashlib.sha256(name.encode()).hexdigest()
        self.partial = dict(list(self.files.items())[:1])

    def test_preflight_accepts_first_upload_and_matching_partial_retry(self, fetch, sleep):
        fetch.side_effect = [{}, self.partial]
        check_pypi.check(self.dist, allow_missing=True)
        check_pypi.check(self.dist, allow_missing=True)
        fetch.assert_called_with("0.1.0a1")
        sleep.assert_not_called()

    def test_verification_retries_transient_and_incomplete_listings(self, fetch, sleep):
        fetch.side_effect = [URLError("temporarily unavailable"), {}, self.partial, self.files]
        check_pypi.check(self.dist)
        self.assertEqual(sleep.call_count, 3)

    def test_verification_waits_for_a_delayed_first_publication(self, fetch, sleep):
        fetch.side_effect = [{}] * 12 + [self.files]
        check_pypi.check(self.dist)
        self.assertGreater(sum(call.args[0] for call in sleep.call_args_list), 60)

    def test_mismatches_and_unexpected_files_fail_immediately(self, fetch, sleep):
        for extra in ("other.whl", next(iter(self.files))):
            for preflight in (True, False):
                fetch.return_value = {**self.files, extra: "incorrect"}
                with self.assertRaisesRegex(ValueError, "SHA256 mismatch"):
                    check_pypi.check(self.dist, allow_missing=preflight)
        sleep.assert_not_called()

    def test_persistent_missing_file_fails(self, fetch, sleep):
        fetch.return_value = self.partial
        with self.assertRaisesRegex(ValueError, "win_amd64"):
            check_pypi.check(self.dist)
        self.assertEqual(sum(call.args[0] for call in sleep.call_args_list), 270)
