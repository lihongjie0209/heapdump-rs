#!/usr/bin/env python3
"""Local-only wholefile proof/cancel checks for prepared P2 driver."""
import tempfile
from pathlib import Path
import unittest
import p2_ab


class WholeFileTests(unittest.TestCase):
    def test_wholefile_includes_classindex_and_metadata_bytes(self):
        with tempfile.TemporaryDirectory()as directory:
            a,b=Path(directory)/'a',Path(directory)/'b'
            a.write_bytes(b'RHEAP002classindex:0,1metadata');b.write_bytes(a.read_bytes())
            digest=lambda p:p2_ab.digest_range(p,0,p.stat().st_size,lambda:None)
            self.assertEqual(digest(a),digest(b))
            b.write_bytes(b'RHEAP002classindex:0,2metadata')
            self.assertNotEqual(digest(a),digest(b))

    def test_hash_checks_lease_and_rejects_truncated_range(self):
        with tempfile.TemporaryDirectory()as directory:
            path=Path(directory)/'a';path.write_bytes(b'abc')
            with self.assertRaises(RuntimeError):p2_ab.digest_range(path,0,4,lambda:None)
            def expired():raise RuntimeError('expired')
            with self.assertRaisesRegex(RuntimeError,'expired'):p2_ab.digest_range(path,0,3,expired)


if __name__=='__main__':unittest.main()
