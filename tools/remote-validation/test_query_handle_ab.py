#!/usr/bin/env python3
"""Pure Q2 complete-result validation checks; no real DB/binary invocation."""
import unittest
from query_handle_ab import GOLDEN_ITEM,validate_result


class ResultTests(unittest.TestCase):
    def good(self):return dict(items=[dict(GOLDEN_ITEM)],scanned_rows='6266176',next_cursor=None,next_offset=None,truncated=False)
    def test_frozen_result_accepts_exact_i64_string(self):self.assertEqual(validate_result(self.good()),self.good())
    def test_incomplete_or_wrong_work_rejected(self):
        for change in [dict(scanned_rows='32336395'),dict(scanned_rows=6266176.0),dict(scanned_rows=True),dict(truncated=True),dict(next_cursor='1'),dict(next_offset=1),dict(items=[]),dict(items=[GOLDEN_ITEM,GOLDEN_ITEM]),dict(items=[dict(address='12885736432',value=9.223372036854776e18)])]:
            with self.subTest(change=change),self.assertRaises(RuntimeError):validate_result(dict(self.good(),**change))
    def test_absent_cursor_is_not_complete(self):
        data=self.good();del data['next_cursor']
        with self.assertRaises(RuntimeError):validate_result(data)


if __name__=='__main__':unittest.main()
