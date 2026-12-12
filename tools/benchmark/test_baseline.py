"""Tests for benchmark evidence parsing; no MAT/JDK needed."""
import importlib.util
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location('baseline', Path(__file__).with_name('run_baseline.py'))
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


class HistogramEvidence(unittest.TestCase):
    def test_counts_and_bytes_parse_without_total_or_headings(self):
        actual = module.parse_histogram('''Class Name | Objects | Shallow Heap
---------------------------
Fixture$Node | 1,234 | 12,345
Fixture | 0 | 0
Total: 2 entries | 1,234 | 12,345
''')
        self.assertEqual(actual,[{'class_name':'Fixture$Node','count':'1234','shallow_size':'12345'},
                                 {'class_name':'Fixture','count':'0','shallow_size':'0'}])

    def test_nearest_rank_p95_handles_single_and_twenty_samples(self):
        self.assertEqual(module.percentile95([5]),5)
        self.assertEqual(module.percentile95(list(range(1,21))),19)

    def test_cli_envelope_and_raw_data_are_both_readable(self):
        rows=[{'class_name':'Fixture','count':'3'}]
        self.assertEqual(module.cli_rows({'data':{'items':rows}}),rows)
        self.assertEqual(module.cli_rows(rows),rows)


if __name__=='__main__':
    unittest.main()
