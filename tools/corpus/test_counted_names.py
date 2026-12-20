"""Tests of the independent inventory name check on constructed rows."""
import struct
import unittest

from check_m2 import counted_names


def fixture(text):
    raw = text.encode("utf-16-le")
    directory = bytearray(158)
    struct.pack_into(">HH", directory, 23, 1, 2)
    struct.pack_into(">I", directory, 64, 86)
    row = bytearray(79)
    struct.pack_into(">III", row, 0, 0, 1, 12)
    directory.extend(row + struct.pack("<H", len(raw) + 2) + raw + bytes(3))
    descriptor = len(directory)
    directory.extend(struct.pack(">H", 106) + bytes(106) + b"CB__END\0")
    return directory, descriptor


class NameTests(unittest.TestCase):
    header = {"directory_offset": 0, "nested_candidates": []}

    def test_inventory_spelling_keeps_genuine_first_character(self):
        for marker, size in [("@", 64), ("6", 54), ("B", 66)]:
            text = marker + "n" * (size // 2 - 2)
            data, descriptor = fixture(text)
            display, frozen, entry = counted_names(data, self.header)[descriptor]
            self.assertEqual(display, text)
            self.assertEqual(frozen, marker + text)
            self.assertEqual(entry["raw_name"], text)
            self.assertEqual(entry["name_range"]["length"], size - 2)

    def test_control_prefix_separates_the_length_word_from_the_display_name(self):
        for marker in ("\x03", "\x05"):
            text = "CATStorageProperty"
            data, descriptor = fixture(marker + text)
            display, frozen, entry = counted_names(data, self.header)[descriptor]
            self.assertEqual((display, frozen, entry["raw_name"]), (text, text, marker + text))
            data[descriptor - 1] = 1
            with self.assertRaises(ValueError):
                counted_names(data, self.header)
