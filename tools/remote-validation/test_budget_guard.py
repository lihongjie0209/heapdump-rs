#!/usr/bin/env python3
"""Local-only lease80 opt-in and initial-write-budget tests; no SSH or disk filling."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
from types import SimpleNamespace
import host_guard
from lease_receiver import THRESHOLD, validate, valid_lease

GIB=1024**3


class BudgetGuardTests(unittest.TestCase):
    def payload(self, threshold=80*GIB):
        return dict(window='budget-local-test',status='ok',drive='D',free_bytes=200*GIB,
                    threshold=threshold,observed_utc='2026-12-12T00:00:00Z')

    def test_default160_rejects_80_unless_consumer_explicit(self):
        state=validate(self.payload(),'budget-local-test')
        self.assertFalse(valid_lease(state,'budget-local-test'))
        self.assertTrue(valid_lease(state,'budget-local-test',expected_threshold=80*GIB))
        normal=validate(self.payload(THRESHOLD),'budget-local-test')
        self.assertTrue(valid_lease(normal,'budget-local-test'))
        self.assertFalse(valid_lease(normal,'budget-local-test',expected_threshold=80*GIB))

    def test_expiry_stop_and_lowdisk_fail_closed(self):
        state=validate(self.payload(),'budget-local-test');kw=dict(expected_threshold=80*GIB)
        self.assertFalse(valid_lease(state,'budget-local-test',state['received_monotonic']+30.01,**kw))
        self.assertFalse(valid_lease(dict(state,status='stop'),'budget-local-test',**kw))
        self.assertFalse(valid_lease(dict(state,free_bytes=80*GIB-1),'budget-local-test',**kw))
        with self.assertRaises(ValueError):validate(self.payload(81*GIB),'budget-local-test')

    def test_initial_budget195_then_runtime80(self):
        self.assertFalse(host_guard.budget_allows(195*GIB-1,80,115,True))
        self.assertTrue(host_guard.budget_allows(195*GIB,80,115,True))
        self.assertTrue(host_guard.budget_allows(80*GIB,80,115,False))
        self.assertFalse(host_guard.budget_allows(80*GIB-1,80,115,False))
        with self.assertRaises(ValueError):host_guard.budget_allows(200*GIB,80,None,True)
        self.assertTrue(host_guard.budget_allows(160*GIB,160,None,True))

    def test_query_only_requires_explicit_zero_and_floor(self):
        self.assertTrue(host_guard.budget_allows(80*GIB,80,0,True))
        self.assertFalse(host_guard.budget_allows(80*GIB-1,80,0,True))
        with self.assertRaises(ValueError):host_guard.budget_allows(200*GIB,80,4,True)

    def test_explicit_one_and_two_gib_import_budgets_keep_runtime_floor(self):
        for budget in [0.5, 1, 2]:
            self.assertFalse(host_guard.budget_allows(int((80+budget)*GIB)-1, 80, budget, True))
            self.assertTrue(host_guard.budget_allows(int((80+budget)*GIB), 80, budget, True))
            self.assertTrue(host_guard.budget_allows(80*GIB, 80, budget, False))
            self.assertFalse(host_guard.budget_allows(80*GIB-1, 80, budget, False))

    def test_small_import_budget85_then_runtime80(self):
        self.assertFalse(host_guard.budget_allows(85*GIB-1,80,5,True))
        self.assertTrue(host_guard.budget_allows(85*GIB,80,5,True))
        self.assertTrue(host_guard.budget_allows(80*GIB,80,5,False))
        self.assertFalse(host_guard.budget_allows(80*GIB-1,80,5,False))

    def test_one_large_diagnostic_budget100_then_runtime80(self):
        self.assertFalse(host_guard.budget_allows(100*GIB-1,80,20,True))
        self.assertTrue(host_guard.budget_allows(100*GIB,80,20,True))
        self.assertTrue(host_guard.budget_allows(80*GIB,80,20,False))
        self.assertFalse(host_guard.budget_allows(80*GIB-1,80,20,False))

    def test_three_gib_retained_pilot_budget83_then_runtime80(self):
        self.assertFalse(host_guard.budget_allows(83*GIB-1,80,3,True))
        self.assertTrue(host_guard.budget_allows(83*GIB,80,3,True))
        self.assertTrue(host_guard.budget_allows(80*GIB,80,3,False))
        self.assertFalse(host_guard.budget_allows(80*GIB-1,80,3,False))

    def test_initial_budget_failure_publishes_stop_without_any_ssh(self):
        with tempfile.TemporaryDirectory()as directory:
            log=Path(directory)/'log.jsonl';received=[]
            def fake_run(argv,**kwargs):
                if argv[-2]=='home-windows':
                    return SimpleNamespace(stdout=json.dumps(dict(drive='D',free_bytes=194*GIB)))
                received.append(json.loads(kwargs['input']))
                return SimpleNamespace(stdout=json.dumps(dict(window='budget-local-test',status='stop')))
            args=['host_guard.py','--window','budget-local-test','--log',str(log),'--done-file',str(Path(directory)/'done'),'--min-free-gib','80','--planned-write-gib','115']
            with patch('sys.argv',args),patch.object(host_guard.subprocess,'run',fake_run):host_guard.main()
            self.assertEqual(len(received),1)
            self.assertEqual(received[0]['status'],'stop')
            self.assertEqual(received[0]['threshold'],80*GIB)
            self.assertTrue(json.loads(log.read_text())['initial_budget_check'])


if __name__=='__main__':unittest.main()
