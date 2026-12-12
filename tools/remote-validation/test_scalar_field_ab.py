"""Pure preparation tests: no SSH, large input, subprocess or real lease access."""
import ast
import importlib.util
from pathlib import Path
import sys
import unittest

# Shared parent-owned dependency modules are read only; no stale local copies.
SHARED = Path('/root/code/heapdump-rs/tools/remote-validation')
sys.path.insert(0, str(SHARED))
FILE = Path(__file__).with_name('scalar_field_ab.py')
spec = importlib.util.spec_from_file_location('scalar_field_ab', FILE)
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


class ScalarProtocol(unittest.TestCase):
    def result(self):
        return dict(items=[dict(module.GOLDEN_ITEM)], scanned_rows='6266176',
                    truncated=False, next_cursor=None, next_offset=None)

    def test_exact_long_and_complete_scan(self):
        module.validate_result(self.result())
        data = self.result(); data['scanned_rows'] = 6266176
        module.validate_result(data)

    def test_semantic_failures(self):
        for change in [dict(truncated=True), dict(scanned_rows='6266175'),
                       dict(scanned_rows=True), dict(scanned_rows=6266176.0),
                       dict(next_cursor='cursor'), dict(next_offset=1),
                       dict(items=[]), dict(items=[dict(address='12885736432', value=9223372036854775807)]),
                       dict(items=[dict(address='12885736433', value='9223372036854775807')])]:
            with self.subTest(change=change), self.assertRaises(Exception):
                module.validate_result(self.result() | change)

    def test_missing_completion_metadata(self):
        for key in ['next_cursor', 'next_offset', 'scanned_rows', 'truncated']:
            data = self.result(); del data[key]
            with self.subTest(key=key), self.assertRaises(Exception):
                module.validate_result(data)

    def test_frozen_baseline_and_immutable_input(self):
        self.assertEqual(module.BASELINE_SHA, '93732103052fe5b97cfd59bdd29c17c2df7c5a7abdcd8073ad0b72902433dc14')
        self.assertEqual(module.DB_BYTES, 16946302855)
        self.assertEqual(module.DB_SHA, '87f71154c750e344ac956894b22e869e390bdd709ea1bbdca56614243e0e6caa')
        self.assertEqual(module.WINDOW, 'root-h2-scalar-q3-ab-20261212-07')
        self.assertEqual(module.CANDIDATE_SHA, '07399311a7b1687af18c48bd058f9abb2a897dc0d74cbc1a4fb18371bd01859c')
        self.assertEqual(module.CANDIDATE_SOURCE, '906853c')
        ast.parse(FILE.read_text())


if __name__ == '__main__':
    unittest.main()
