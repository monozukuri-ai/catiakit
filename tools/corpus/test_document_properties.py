"""Cross-check dictionary bytes, selectors and discontiguous stream spans."""
import copy
import unittest

from check_document_properties import check_catalog_text


class ProductEvidenceTests(unittest.TestCase):
    def setUp(self):
        self.data = b"\x32\xcb\x00\x00\x00\xe6" + b"gap" + b"\x97\xa5"
        self.stream = {
            "id": 9, "logical_length": 8,
            "extents": [
                {"file_range": {"offset": 0}, "logical_offset": 0, "logical_length": 6},
                {"file_range": {"offset": 9}, "logical_offset": 6, "logical_length": 2},
            ],
        }
        self.text = {
            "ordinal": 203, "value": "日",
            "source": {
                "stream_id": 9, "logical_offset": 0, "length": 5,
                "file_ranges": [{"offset": 0, "length": 5}],
            },
            "dictionary_source": {
                "stream_id": 9, "logical_offset": 5, "length": 3,
                "file_ranges": [{"offset": 5, "length": 1}, {"offset": 9, "length": 2}],
            },
        }

    def test_utf8_can_cross_extents(self):
        check_catalog_text(self.data, self.stream, self.text)
        for key, wrong in (("ordinal", 202), ("value", "a")):
            with self.assertRaises(AssertionError):
                check_catalog_text(self.data, self.stream, {**self.text, key: wrong})

    def test_reported_ranges_must_match_the_stream(self):
        for key, wrong in (("stream_id", 10), ("logical_offset", 6),
                           ("file_ranges", [{"offset": 5, "length": 3}])):
            text = copy.deepcopy(self.text)
            text["dictionary_source"][key] = wrong
            with self.assertRaises(AssertionError):
                check_catalog_text(self.data, self.stream, text)

    def test_null_is_not_ordinal_203(self):
        self.text["source"].update(length=1, file_ranges=[{"offset": 0, "length": 1}])
        self.text["ordinal"] = 202
        check_catalog_text(b"\xfd" + self.data[1:], self.stream, self.text)
        self.text["ordinal"] = 203
        with self.assertRaises(AssertionError):
            check_catalog_text(b"\xfe" + self.data[1:], self.stream, self.text)
