#!/usr/bin/env python3
"""Pure local budget/identity/ONLY-file guards; no SSH or native execution."""
import contextlib
import io
from pathlib import Path
import tempfile
import unittest
import m1_large_diagnostic as m

class DiagnosticTests(unittest.TestCase):
    def test_frozen_identity_is_m1_not_a_later_query_candidate(self):
        self.assertEqual(m.CANDIDATE_SOURCE,'9f261a5')
        self.assertEqual(m.CANDIDATE_SHA,'b549a09cde3c7ff8a6e143c13d6be6486b83bcc7a2be30c60dff9b48fd224fcc')
        self.assertEqual(m.DB_SHA,'87f71154c750e344ac956894b22e869e390bdd709ea1bbdca56614243e0e6caa')
        self.assertEqual(m.SOURCE_BYTES,9974245298);self.assertEqual(m.DB_BYTES,16946302855)
    def test_exact_startup_budget_and_no_lower_floor(self):
        m.startup_budget(100*m.GIB,100*m.GIB,30*m.GIB)
        for a,b,c in [(100*m.GIB-1,100*m.GIB,30*m.GIB),(100*m.GIB,100*m.GIB-1,30*m.GIB),(100*m.GIB,100*m.GIB,30*m.GIB-1),(True,100*m.GIB,30*m.GIB)]:
            with self.subTest((a,b,c)),self.assertRaises(RuntimeError):m.startup_budget(a,b,c)
    def test_cli_requires_explicit80_and20(self):
        args=['--candidate','bin','--dump','src','--reference-db','ref','--work-dir','work','--evidence-dir','logs','--window','approved-window']
        with contextlib.redirect_stderr(io.StringIO()):
            for extra in [[],['--min-free-gib','80'],['--min-free-gib','80','--planned-write-gib','115'],['--min-free-gib','160','--planned-write-gib','20']]:
                with self.subTest(extra),self.assertRaises(SystemExit):m.parser().parse_args(args+extra)
        result=m.parser().parse_args(args+['--min-free-gib','80','--planned-write-gib','20']);self.assertEqual(result.planned_write_gib,20)
    def test_only_file_inventory_rejects_logs_and_symlinks(self):
        with tempfile.TemporaryDirectory()as d:
            path=Path(d);db=path/'heap.native';db.write_bytes(b'db');self.assertEqual(m.only_file_inventory(path)[0]['name'],'heap.native')
            log=path/'query.log';log.write_text('unexpected')
            with self.assertRaises(RuntimeError):m.only_file_inventory(path)
            log.unlink();db.unlink();outside=path.parent/'m1-test-link-target';db.symlink_to(outside)
            with self.assertRaises(RuntimeError):m.only_file_inventory(path)
    def test_allocated_budget_excludes_source_and_deduplicates_links(self):
        with tempfile.TemporaryDirectory()as d:
            path=Path(d);source=path/'canonical';source.write_bytes(b'x'*16384);work=path/'work';work.mkdir();logs=path/'logs';logs.mkdir()
            import os
            os.link(source,work/'heap.hprof');output=work/'heap.native';output.write_bytes(b'y'*8192);os.link(output,work/'temporary-publication-link');info=source.stat()
            self.assertEqual(m.allocated_bytes([work,logs],(info.st_dev,info.st_ino)),output.stat().st_blocks*512)
    def test_frozen_graph_histogram_and_complete_query(self):
        toc={'snapshots':[{'objects':{'count':m.OBJECTS},'edges':{'count':m.EDGES},'histogram':[dict(class_name=f'org.h2.C{i}',count='1')for i in range(136)],'metadata':{},'analysis_warnings':[]}]}
        self.assertEqual(len(m.snapshot_signature(toc)['h2_counts']),136);toc['snapshots'][0]['edges']['count']+=1
        with self.assertRaises(RuntimeError):m.snapshot_signature(toc)
        good=dict(items=[dict(address='12885736432',value='9223372036854775807')],scanned_rows='6266176',next_cursor=None,next_offset=None,truncated=False)
        self.assertEqual(m.validate_result(good),good)
        for change in [dict(scanned_rows='32336395'),dict(next_offset=1),dict(truncated=True),dict(items=[])]:
            with self.subTest(change),self.assertRaises(RuntimeError):m.validate_result(dict(good,**change))

if __name__=='__main__':unittest.main()
