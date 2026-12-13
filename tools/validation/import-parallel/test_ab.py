import importlib.util
from pathlib import Path
import tempfile
import unittest

spec = importlib.util.spec_from_file_location('parallel_ab', Path(__file__).with_name('ab.py'))
ab = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ab)


class ContractTests(unittest.TestCase):
    def result(self):
        return dict(schema=1, source_bytes=ab.SOURCE_BYTES, phase_seconds=1.0,
                    signature_seconds=2.0, signature=dict(snapshots=1,
                    objects=ab.OBJECTS, edges=ab.EDGES, sha256='a' * 64))

    def test_complete_signature_gate(self):
        result = self.result()
        self.assertEqual(ab.semantic(result), result['signature'])
        for key, value in [('sha256', 'a' * 63), ('objects', ab.OBJECTS - 1), ('edges', True)]:
            changed = self.result()
            changed['signature'][key] = value
            with self.assertRaises(Exception):
                ab.semantic(changed)

    def test_phase_and_signature_metrics_reject_nonfinite(self):
        ab.validate_measurement(self.result())
        for value in [float('inf'), float('nan'), -1, True, '1']:
            changed = self.result()
            changed['phase_seconds'] = value
            with self.assertRaises(Exception):
                ab.validate_measurement(changed)

    def test_log_symlink_rejected_without_reading_target(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'link').symlink_to('/nonexistent')
            with self.assertRaises(Exception):
                ab.allocated_bytes(root)

    def test_budget_accounts_allocated_not_logical_bytes(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            path = root / 'sparse'
            with path.open('wb') as target:
                target.truncate(128 * 1024**2)
            self.assertEqual(ab.allocated_bytes(root), path.stat().st_blocks * 512)


if __name__ == '__main__':
    unittest.main()
