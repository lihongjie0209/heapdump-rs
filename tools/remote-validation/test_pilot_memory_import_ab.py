"""Pure local guards/oracles only; no SSH, source access or native process."""
import contextlib
import copy
import io
import math
from pathlib import Path
import tempfile
import unittest
import pilot_memory_import_ab as m


class PilotTests(unittest.TestCase):
    def query(self, label):
        return dict(items=copy.deepcopy(m.EXPECTED_ITEMS[label]), scanned_rows='100202', next_cursor=None, next_offset=None, truncated=False)
    def histogram(self):
        rows=[dict(class_name=name,count=str(count))for name,count in m.CLASS_COUNTS.items()]
        rows += [dict(class_name=f'org.h2.C{i}',count='1')for i in range(133)]
        rows += [dict(class_name='org.h2.value.Value[]',count='100012')]
        return dict(items=rows,next_offset=None,truncated=False)
    def summary(self):
        return dict(snapshot_index=0,include_weak=False,object_count='1000',class_count='136',root_count='5',reachable_count='990',unreachable_count='10',shallow_size='4096',warnings=[],storage_format='native_snapshot')
    def test_fixed_input_and_independent_memory_binary_identities(self):
        self.assertEqual(str(m.SOURCE),'/root/heapdump-rs-validation/20261212/large-generation/pilot-50000/heap.hprof')
        self.assertEqual(m.SOURCE_BYTES,242407538)
        self.assertEqual(m.SOURCE_SHA,'a7be7684844866b2c4265163ef1b2d0200280bc7c5a3dbb9852e7ced86c2245b')
        self.assertEqual(m.BASELINE_SOURCE,'6690aed');self.assertEqual(m.CANDIDATE_SOURCE,'508ce2c')
        self.assertEqual(m.BASELINE_SHA,'767033f7254d24662bf93abe3870490a6d5b3500ea47b41720fefa3023f6ac1b')
        self.assertEqual(m.CANDIDATE_SHA,'17d9a90cddc1113fa9066b7c690772fbc38fe03e4203721e76469c4c36ba53e7')
    def test_startup85_then_runtime_budget5(self):
        m.startup_budget(85*m.GIB,120*m.GIB,30*m.GIB)
        for a,b,c in [(85*m.GIB-1,120*m.GIB,30*m.GIB),(85*m.GIB,120*m.GIB-1,30*m.GIB),(85*m.GIB,120*m.GIB,30*m.GIB-1),(True,120*m.GIB,30*m.GIB)]:
            with self.subTest((a,b,c)),self.assertRaises(RuntimeError):m.startup_budget(a,b,c)
        m.check_allocated_budget(5*m.GIB)
        for value in [5*m.GIB+1,-1,True]:
            with self.subTest(value),self.assertRaises(RuntimeError):m.check_allocated_budget(value)
    def test_explicit_budget_rejects_read_only_mode_and_lower_floor(self):
        args=['--baseline','a','--candidate','b','--source','src','--work-dir','work','--evidence-dir','logs','--window',m.WINDOW]
        with contextlib.redirect_stderr(io.StringIO()):
            for suffix in [[],['--min-free-gib','80','--planned-write-gib','0'],['--min-free-gib','160','--planned-write-gib','5']]:
                with self.subTest(suffix),self.assertRaises(SystemExit):m.parser().parse_args(args+suffix)
        self.assertEqual(m.parser().parse_args(args+['--min-free-gib','80','--planned-write-gib','5']).planned_write_gib,5)
    def test_max_min_exact_frozen_addresses_multiplicity_and_full_scan(self):
        for label in ['max','min']:
            self.assertEqual(m.validate_query(self.query(label),label),self.query(label))
            changes=[dict(items=[]),dict(scanned_rows='100201'),dict(scanned_rows=True),dict(scanned_rows=100202.0),dict(truncated=True),dict(next_cursor='1'),dict(next_offset=1)]
            for change in changes:
                with self.subTest(label=label,change=change),self.assertRaises(RuntimeError):m.validate_query(dict(self.query(label),**change),label)
            data=self.query(label);del data['next_cursor']
            with self.assertRaises(RuntimeError):m.validate_query(data,label)
        data=self.query('max');data['items'][0]['value']=9223372036854775807
        with self.assertRaises(RuntimeError):m.validate_query(data,'max')
        data=self.query('min');data['items'].reverse()
        with self.assertRaises(RuntimeError):m.validate_query(data,'min')
    def test_histogram_requires_complete136_and_no_loader_collision(self):
        m.validate_histogram(self.histogram())
        for change in [dict(truncated=True),dict(next_offset='1')]:
            with self.subTest(change),self.assertRaises(RuntimeError):m.validate_histogram(dict(self.histogram(),**change))
        data=self.histogram();data['items'].append(copy.deepcopy(data['items'][0]))
        with self.assertRaises(RuntimeError):m.validate_histogram(data)
        data=self.histogram();data['items'][0]['count']='100203'
        with self.assertRaises(RuntimeError):m.validate_histogram(data)
        data=self.histogram();data['items'].pop(3)
        with self.assertRaises(RuntimeError):m.validate_histogram(data)
    def test_summary_keeps_full_data_and_reachability_arithmetic(self):
        self.assertEqual(m.validate_summary(self.summary()),self.summary())
        for change in [dict(reachable_count='999'),dict(object_count=True),dict(snapshot_index=False),dict(include_weak=True),dict(warnings=None),dict(storage_format='duckdb')]:
            with self.subTest(change),self.assertRaises(RuntimeError):m.validate_summary(dict(self.summary(),**change))
    def test_info_checks_actual_moved_path_not_normalized_heapdata(self):
        path=Path('/new/only-file/heap.native')
        data=dict(database_path=str(path),source_name='heap.hprof',source_sha256=m.SOURCE_SHA,source_size=str(m.SOURCE_BYTES),schema_version=2,snapshot_count=1)
        self.assertEqual(m.validate_info(data,path),data)
        for change in [dict(database_path='/other'),dict(source_sha256='f'*64),dict(schema_version=True),dict(snapshot_count=2)]:
            with self.subTest(change),self.assertRaises(RuntimeError):m.validate_info(dict(data,**change),path)
    def test_wholefile_bytes_and_digest_must_be_identical(self):
        golden=dict(bytes=400000000,sha256='a'*64)
        self.assertEqual(m.validate_file_identity(None,golden),golden)
        self.assertEqual(m.validate_file_identity(golden,dict(golden)),golden)
        for actual in [dict(golden,bytes=400000001),dict(golden,sha256='b'*64),dict(golden,bytes=True),dict(golden,sha256='a')]:
            with self.subTest(actual),self.assertRaises(RuntimeError):m.validate_file_identity(golden,actual)
    def test_metrics_must_be_finite_and_rss_positive(self):
        good=dict(wall_seconds=1.2,user_seconds=0.9,system_seconds=0.2,peak_rss_kib=200000)
        self.assertEqual(m.validate_metrics(good),good)
        for change in [dict(wall_seconds=math.nan),dict(user_seconds=math.inf),dict(system_seconds=-1),dict(wall_seconds=True),dict(peak_rss_kib=0),dict(peak_rss_kib=True)]:
            with self.subTest(change),self.assertRaises(RuntimeError):m.validate_metrics(dict(good,**change))
    def test_shared_only_file_and_allocated_guard_exclude_source_hardlink(self):
        with tempfile.TemporaryDirectory()as root:
            root=Path(root);source=root/'source';source.write_bytes(b'x'*8192);work=root/'work';work.mkdir();logs=root/'logs';logs.mkdir()
            os=__import__('os');os.link(source,work/'heap.hprof');db=work/'heap.native';db.write_bytes(b'y'*4096)
            info=source.stat();self.assertEqual(m.allocated_bytes([work,logs],(info.st_dev,info.st_ino)),db.stat().st_blocks*512)
            with self.assertRaises(RuntimeError):m.only_file_inventory(work)
            (work/'heap.hprof').unlink();self.assertEqual(m.only_file_inventory(work)[0]['bytes'],4096)


if __name__=='__main__':unittest.main()
