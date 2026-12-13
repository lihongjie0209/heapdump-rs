import importlib.util
import json
from pathlib import Path
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location('parser_scaling', Path(__file__).with_name('scaling.py'))
scaling = importlib.util.module_from_spec(spec)
spec.loader.exec_module(scaling)


class TopologyTests(unittest.TestCase):
    def rows(self):
        return [{'cpu': n, 'core': n // 2, 'socket': 0, 'online': True} for n in range(16)]

    def test_selects_distinct_cores_not_smt_siblings(self):
        with patch.object(scaling.subprocess, 'check_output', return_value=json.dumps({'cpus': self.rows()})), patch.object(scaling.os, 'sched_getaffinity', return_value=set(range(16))):
            cpus, _ = scaling.physical_cpus()
            self.assertEqual(cpus, list(range(0, 16, 2)))

    def test_affinity_or_offline_cores_cannot_masquerade_as_eight(self):
        rows = self.rows()
        rows[14]['online'] = rows[15]['online'] = False
        with patch.object(scaling.subprocess, 'check_output', return_value=json.dumps({'cpus': rows})), patch.object(scaling.os, 'sched_getaffinity', return_value=set(range(16))):
            with self.assertRaises(RuntimeError):
                scaling.physical_cpus()
        with patch.object(scaling.subprocess, 'check_output', return_value=json.dumps({'cpus': self.rows()})), patch.object(scaling.os, 'sched_getaffinity', return_value=set(range(8))):
            with self.assertRaises(RuntimeError):
                scaling.physical_cpus()

    def test_schedule_keeps_each_worker_count_three_times(self):
        schedule = scaling.schedule()
        self.assertEqual(len(schedule), 12)
        for workers in [1, 2, 4, 8]:
            self.assertEqual(sum(w == workers for _, w in schedule), 3)
        self.assertEqual(len(set(schedule)), 12)


if __name__ == '__main__':
    unittest.main()
