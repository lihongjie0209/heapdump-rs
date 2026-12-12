"""Local-only safety tests; no SSH, canonical input, perf or native execution."""
import importlib.util
import pathlib
import signal
import subprocess
import sys
import time
import unittest

HERE = pathlib.Path(__file__).parent
spec = importlib.util.spec_from_file_location('profile_runner', HERE/'home_ubuntu_h2_profile.py')
runner = importlib.util.module_from_spec(spec)
spec.loader.exec_module(runner)
SHARED = '/root/code/heapdump-rs/tools/remote-validation/lease_receiver.py'


class Safety(unittest.TestCase):
    def test_shared_lease(self):
        state = dict(window='test', status='ok', drive='D', free_bytes=200*runner.GIB,
                     threshold=160*runner.GIB, observed_utc='test', received_monotonic=100,
                     boot_id=pathlib.Path('/proc/sys/kernel/random/boot_id').read_text().strip())
        runner.validate_lease(state, 'test', 101, SHARED)
        for change in [dict(window='other'), dict(status='stop'), dict(free_bytes=0),
                       dict(boot_id='other'), dict(received_monotonic=float('nan')),
                       dict(received_monotonic=0), dict(received_monotonic=102)]:
            with self.subTest(change=change), self.assertRaises(runner.GuardError):
                runner.validate_lease(state | change, 'test', 101, SHARED)

    def test_owned_group_and_reused_identity(self):
        child = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(30)'], start_new_session=True)
        try:
            owner = runner.proc(child.pid)
            runner.verify_owner(owner)
            with self.assertRaises(runner.GuardError):
                runner.signal_owner(owner | dict(start_ticks=owner['start_ticks']+1), signal.SIGTERM)
            self.assertIsNone(child.poll())
            self.assertTrue(runner.signal_owner(owner, signal.SIGTERM))
            child.wait(timeout=3)
        finally:
            if child.poll() is None:
                child.kill()
                child.wait()

    def test_coordinator_group_refused(self):
        import os
        with self.assertRaises(runner.GuardError):
            runner.verify_owner(runner.proc(os.getpid()))


if __name__ == '__main__':
    unittest.main()

class StackFilter(unittest.TestCase):
    def test_pid_and_leaf_mode(self):
        import io
        spec = importlib.util.spec_from_file_location('stack_filter', HERE/'home_ubuntu_h2_stacks.py')
        stacks = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(stacks)
        text = ('heapdump-fe2629 42/42 1.0: 100 cpu-clock:\n'
                ' abc read ([kernel.kallsyms])\n def __x64_sys_read ([kernel.kallsyms])\n\n'
                'heapdump-fe2629 42/43 2.0: 200 cpu-clock:\n abc query (/bin/native)\n\n'
                'heapdump-fe2629 99/99 3.0: 300 cpu-clock:\n abc helper (/bin/helper)\n\n'
                'heapdump-fe2629 42/42 4.0: 50 cpu-clock:\n abc [unknown] ([unknown])\n\n')
        full, user = io.StringIO(), io.StringIO()
        result = stacks.filter_script(io.StringIO(text), full, user, {42})
        self.assertEqual(result['exclusive_period_ns'], {'kernel_read': 100, 'user_leaf': 200, 'unknown_leaf': 50})
        self.assertNotIn('kernel', user.getvalue())
        self.assertNotIn('helper', full.getvalue())
        self.assertEqual(result['native_period_ns'], 350)
