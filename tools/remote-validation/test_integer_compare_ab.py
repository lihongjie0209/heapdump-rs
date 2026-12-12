import unittest
from integer_compare_ab import BASELINE_SHA,GOLDEN_ITEM,validate_result

class IntegerQueryTests(unittest.TestCase):
    def good(self):return dict(items=[dict(GOLDEN_ITEM)],scanned_rows='6266176',next_cursor=None,next_offset=None,truncated=False)
    def test_frozen_q4_and_exact_work(self):
        self.assertEqual(BASELINE_SHA,'a0728a0e6fa50918806d5f56b2211b636dcb9bc79bcd766aebb8326232fe2c75')
        self.assertEqual(validate_result(self.good()),self.good())
    def test_wrong_work_or_rounded_value_rejected(self):
        for change in [dict(scanned_rows=True),dict(scanned_rows='6266175'),dict(items=[dict(address='12885736432',value=9223372036854775807)]),dict(next_offset=1),dict(truncated=True)]:
            with self.subTest(change=change),self.assertRaises(RuntimeError):validate_result(self.good()|change)

if __name__=='__main__':unittest.main()
