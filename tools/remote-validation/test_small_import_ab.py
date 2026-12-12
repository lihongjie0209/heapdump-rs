#!/usr/bin/env python3
"""Local-only preparation checks; no real import, dump hash, binary or SSH."""
from pathlib import Path
import subprocess
import sys
import unittest
import small_import_ab
import test_v2_ab as format_tests


class SmallFormatTests(format_tests.FormatProofTests):
    def setUp(self):
        self.old_runner=format_tests.runner
        format_tests.runner=small_import_ab
        super().setUp()
    def tearDown(self):
        super().tearDown()
        format_tests.runner=self.old_runner
    def test_offsets_and_version_ignored_but_graph_exact(self):
        # The small driver now requires wholefile identity, not graph-only comparison.
        a,b=self.build(2),self.build(2)
        digest=lambda p:small_import_ab.digest_range(p,0,p.stat().st_size,lambda:None)
        self.assertEqual(digest(a),digest(b))
        _,toc=small_import_ab.directory(b,lambda:None)
        self.assertEqual(small_import_ab.validate_class_index(b,toc,lambda:None)[0]['sampled_dense_ids'],[0])
        c=self.build(2,edge=b'x'*32)
        self.assertNotEqual(digest(a),digest(c))
    def test_cancellation_checked_during_hash(self):
        path=self.build(2)
        def fail():raise RuntimeError('lease expired')
        with self.assertRaisesRegex(RuntimeError,'lease expired'):small_import_ab.digest_range(path,0,path.stat().st_size,fail)


class FailClosedTests(unittest.TestCase):
    def test_missing_candidates_fail_before_any_guard_or_file_access(self):
        result=subprocess.run([sys.executable,str(Path(small_import_ab.__file__))],capture_output=True,text=True)
        self.assertEqual(result.returncode,2)
        self.assertIn('--candidate',result.stderr)
        self.assertIn('--candidate-sha256',result.stderr)
    def test_zero_budget_not_allowed_for_imports(self):
        result=subprocess.run([sys.executable,str(Path(small_import_ab.__file__)),'--planned-write-gib','0'],capture_output=True,text=True)
        self.assertEqual(result.returncode,2)
        self.assertIn('invalid choice',result.stderr)


if __name__=='__main__':unittest.main()
