import contextlib
import io
import unittest
import typed_field_ab as typed
import numeric_literal_ab as numeric
import writer_columns_ab as writer

GIB=1024**3

class ContinuedProtocols(unittest.TestCase):
    def test_numeric_cache_protocol_pins_previous_product_and_complete_scan(self):
        self.assertEqual(numeric.BASELINE_SHA, 'baeb6ea1151f42c3002b4a78f5d118731be25274d42e45141b943885624ef7da')
        self.assertEqual(numeric.WINDOW, 'root-h2-numeric-literal-ab-20261213-19')
        value = dict(items=[dict(numeric.GOLDEN_ITEM)], scanned_rows='6266176', next_cursor=None, next_offset=None, truncated=False)
        self.assertEqual(numeric.validate_result(value), value)
        with self.assertRaises(RuntimeError): numeric.validate_result(value | dict(truncated=True))
        with self.assertRaises(RuntimeError): numeric.validate_result(value | dict(items=[dict(address='12885736432', value='9223372036854775806')]))

    def test_typed_frozen_baseline_and_complete_long(self):
        self.assertEqual(typed.BASELINE_SHA,'7394c0698ebd38ec031b28e6b2a02fbd1a840b3ed8c850240aa86ff71a0641bf')
        value=dict(items=[dict(typed.GOLDEN_ITEM)],scanned_rows='6266176',next_cursor=None,next_offset=None,truncated=False)
        self.assertEqual(typed.validate_result(value),value)
        with self.assertRaises(RuntimeError):typed.validate_result(value|dict(scanned_rows='6266175'))
    def test_writer_three_gib_is_explicit_not_zero_or_five(self):
        args=['--baseline','base','--candidate','candidate','--source','source','--work-dir','work','--evidence-dir','evidence','--window',writer.WINDOW,'--min-free-gib','80','--baseline-sha256','a'*64,'--candidate-sha256','b'*64,'--baseline-source','baseline','--candidate-source','candidate']
        with contextlib.redirect_stderr(io.StringIO()):
            for budget in ['0','5']:
                with self.subTest(budget=budget),self.assertRaises(SystemExit):writer.parser().parse_args(args+['--planned-write-gib',budget])
        self.assertEqual(writer.parser().parse_args(args+['--planned-write-gib','3']).planned_write_gib,3)
    def test_writer_reserve_and_actual_allocations(self):
        writer.startup_budget(83*GIB,120*GIB,30*GIB)
        with self.assertRaises(RuntimeError):writer.startup_budget(83*GIB-1,120*GIB,30*GIB)
        writer.check_allocated_budget(3*GIB)
        with self.assertRaises(RuntimeError):writer.check_allocated_budget(3*GIB+1)
    def test_exact_database_fingerprint_must_not_be_normalized(self):
        golden=dict(bytes=415906944,sha256='44677898a9440dbcd1ca80d993cb014042a1dad467c555b551db466b1951dc6a')
        self.assertEqual(writer.validate_file_identity(golden,dict(golden)),golden)
        with self.assertRaises(RuntimeError):writer.validate_file_identity(golden,golden|dict(sha256='a'*64))

if __name__=='__main__':unittest.main()
