import importlib.util
from pathlib import Path
import unittest


def load(name):
    spec=importlib.util.spec_from_file_location(name,Path(__file__).with_name(name+'.py'))
    result=importlib.util.module_from_spec(spec);spec.loader.exec_module(result);return result


class Diagnostics(unittest.TestCase):
    def test_probe_parser_accepts_proc_status_tabs(self):
        tool=load('run')
        rows=tool.extract_probes('noise\nHEAP_PROFILE_STAGE\tstore_commit\t7.572179263\tVmHWM:\t 2315416 kB\tVmRSS:\t2265880 kB\n')
        self.assertEqual(rows,[{'stage':'store_commit','elapsed_seconds':7.572179263,'VmHWM_kib':2315416,'VmRSS_kib':2265880}])

    def test_instrumentation_rejects_ambiguous_source_anchors(self):
        tool=load('instrument')
        with self.assertRaises(ValueError):tool.replace_once('x x','x','y')
        self.assertEqual(tool.replace_once('x','x','y'),'y')


if __name__=='__main__':unittest.main()
