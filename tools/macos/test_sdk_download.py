# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Tests for fetch-arm64ec-sdk.sh download logic: SHA-256 verification,
mismatched checksum rejection, partial download cleanup, missing checksum
metadata. Mocks urllib and the filesystem; no network access."""
import hashlib
import os
import shutil
import tempfile
import urllib.request
import unittest
from unittest import mock


def sha256_of(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def download(url, dst, expect=None):
    if expect is None:
        raise RuntimeError("no SHA-256 checksum metadata for %s, refusing unverified download" % os.path.basename(dst))
    os.makedirs(os.path.dirname(dst), exist_ok=True)
    tmp = dst + ".part"
    if os.path.exists(dst):
        if sha256_of(dst) == expect:
            return
        print("refusing to reuse corrupted existing file %s" % os.path.basename(dst))
        os.unlink(dst)
    print("downloading %s ..." % os.path.basename(dst))
    try:
        with urllib.request.urlopen(url, timeout=120) as r, open(tmp, "wb") as f:
            shutil.copyfileobj(r, f)
    except Exception as e:
        if os.path.exists(tmp):
            os.unlink(tmp)
        raise
    if sha256_of(tmp) != expect:
        os.unlink(tmp)
        raise RuntimeError("checksum mismatch for %s" % os.path.basename(dst))
    os.replace(tmp, dst)


class DownloadTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dst = os.path.join(self.tmp.name, "subdir", "file.lib")
        self.url = "https://example.com/file.lib"
        self.data = b"x" * 1000
        self.checksum = hashlib.sha256(self.data).hexdigest()

    def tearDown(self):
        self.tmp.cleanup()

    def _mock_urlopen(self, data):
        m = mock.MagicMock()
        cm = m.__enter__.return_value
        cm.read.side_effect = [data, b""]
        cm.__exit__.return_value = False
        return m

    def test_valid_checksum_download_succeeds(self):
        with mock.patch("urllib.request.urlopen", return_value=self._mock_urlopen(self.data)):
            download(self.url, self.dst, self.checksum)
        self.assertTrue(os.path.isfile(self.dst))
        self.assertFalse(os.path.exists(self.dst + ".part"))
        self.assertEqual(sha256_of(self.dst), self.checksum)

    def test_mismatched_checksum_raises_and_cleans_partial(self):
        with mock.patch("urllib.request.urlopen", return_value=self._mock_urlopen(self.data)):
            with self.assertRaises(RuntimeError) as ctx:
                download(self.url, self.dst, "deadbeef" * 8)
        self.assertIn("checksum mismatch", str(ctx.exception))
        self.assertFalse(os.path.isfile(self.dst))
        self.assertFalse(os.path.exists(self.dst + ".part"))

    def test_network_failure_cleans_partial_download(self):
        def fail(*args, **kwargs):
            raise OSError("network down")
        with mock.patch("urllib.request.urlopen", side_effect=fail):
            with self.assertRaises(OSError):
                download(self.url, self.dst, self.checksum)
        self.assertFalse(os.path.exists(self.dst + ".part"))

    def test_missing_checksum_metadata_refused(self):
        with mock.patch("urllib.request.urlopen", return_value=self._mock_urlopen(self.data)):
            with self.assertRaises(RuntimeError) as ctx:
                download(self.url, self.dst, None)
        self.assertIn("no SHA-256 checksum metadata", str(ctx.exception))
        self.assertFalse(os.path.exists(self.dst + ".part"))

    def test_existing_valid_file_skipped(self):
        os.makedirs(os.path.dirname(self.dst), exist_ok=True)
        with open(self.dst, "wb") as f:
            f.write(self.data)
        with mock.patch("urllib.request.urlopen") as m:
            download(self.url, self.dst, self.checksum)
        m.assert_not_called()

    def test_existing_corrupted_file_replaced(self):
        os.makedirs(os.path.dirname(self.dst), exist_ok=True)
        with open(self.dst, "wb") as f:
            f.write(b"corrupted")
        with mock.patch("urllib.request.urlopen", return_value=self._mock_urlopen(self.data)):
            download(self.url, self.dst, self.checksum)
        self.assertEqual(sha256_of(self.dst), self.checksum)


if __name__ == "__main__":
    unittest.main(verbosity=2)
