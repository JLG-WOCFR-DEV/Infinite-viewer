#!/usr/bin/env python3
"""Tests of scripts/similarity-corpus.py that need no network: python3 scripts/test-similarity-corpus.py"""

import importlib.util
import struct
import unittest
import zlib
from pathlib import Path

SPEC = importlib.util.spec_from_file_location("corpus", Path(__file__).with_name("similarity-corpus.py"))
corpus = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(corpus)


class Selection(unittest.TestCase):
    def test_series_and_isolated_photos(self):
        names = [
            "aaaa_20200101_120000_000", "aaaa_20200101_120100_000", "aaaa_20200101_120200_000",  # exactly 60 s apart
            "aaaa_20200101_120300_001",  # 60.001 s later: out of the series, and too close to be isolated
            "bbbb_20200101_120030_000",  # another camera at the same time: isolated
            "aaaa_20200101_130000_000",  # an hour later: isolated
            "not-a-burst",
        ]
        series, isolated = corpus.select_bursts(names)
        self.assertEqual(series, [names[:3]])
        self.assertEqual(isolated, sorted([names[4], names[5]]))
        self.assertEqual((series, isolated), corpus.select_bursts(names[::-1]))

    def test_only_sequences_hpatches_introduced(self):
        self.assertEqual(corpus.own_sequences("v_b - []\nv_adam - [ASIFT]\ni_dome - []\nv_a - []\n"), ["v_a", "v_b"])


class Png(unittest.TestCase):
    def test_same_samples(self):
        samples = bytes(range(18))
        png = corpus.ppm_to_png(b"P6\n# note\n3 2\n255\n" + samples)
        self.assertEqual(struct.unpack(">II", png[16:24]), (3, 2))
        start = png.index(b"IDAT")
        length = struct.unpack(">I", png[start - 4 : start])[0]
        rows = zlib.decompress(png[start + 4 : start + 4 + length])
        self.assertEqual(rows, b"\0" + samples[:9] + b"\0" + samples[9:])

    def test_refusals(self):
        for data in (b"P5\n1 1\n255\n\0", b"P6\n2 2\n255\n\0\0\0", b"P6\n1 1\n65535\n" + bytes(6)):
            with self.assertRaises(ValueError):
                corpus.ppm_to_png(data)


if __name__ == "__main__":
    unittest.main()
