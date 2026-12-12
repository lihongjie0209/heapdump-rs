#!/usr/bin/env python3
"""Local-only synthetic format/hash tests; never opens the real H2 dump."""
import hashlib
import json
from pathlib import Path
import struct
import tempfile
import unittest
import v2_ab as runner


class FormatProofTests(unittest.TestCase):
    def setUp(self):
        self.original = runner.SOURCE_BYTES, runner.SOURCE_SHA
        runner.SOURCE_BYTES, runner.SOURCE_SHA = 3, hashlib.sha256(b'raw').hexdigest()
        self.temp = tempfile.TemporaryDirectory()

    def tearDown(self):
        runner.SOURCE_BYTES, runner.SOURCE_SHA = self.original
        self.temp.cleanup()

    def build(self, version, bad_member=False, edge=b''):
        data = bytearray(64)
        def section(payload, width):
            result = dict(offset=len(data), count=len(payload)//width, width=width)
            data.extend(payload)
            return result
        raw = section(b'raw',1)
        obj = bytearray(64)
        struct.pack_into('<QQ',obj,0,123,456)
        snap = dict(metadata={'classes':{}}, analysis_warnings=[], histogram=[{'shallow_size':16}],
                    objects=section(obj,64), edges=section(edge,32))
        for name in ['out_offsets','out_edges','in_offsets','in_edges']:
            snap[name] = section(b'\0'*8,8)
        snap['analysis']=section(b'\0'*16,16)
        if version==2:
            snap['class_objects']=section(struct.pack('<I',99 if bad_member else 0),4)
            snap['class_buckets']=[dict(class_address=456,offset=0,count=1)]
        toc=dict(metadata={'source_sha256':runner.SOURCE_SHA},header={'id_size':8},raw=raw,snapshots=[snap])
        encoded=json.dumps(toc).encode();offset=len(data);data.extend(encoded)
        head=bytearray(64);head[:8]=b'RHEAP001'if version==1 else b'RHEAP002'
        struct.pack_into('<I',head,8,version);struct.pack_into('<QQ',head,16,offset,len(encoded))
        foot=bytearray(64);foot[:8]=b'RHEAPEND';foot[16:32]=head[16:32];foot[32:]=hashlib.sha256(encoded).digest()
        data[:64]=head;data.extend(foot)
        path=Path(self.temp.name)/f'v{version}-{bad_member}-{len(edge)}';path.write_bytes(data)
        return path

    def test_offsets_and_version_ignored_but_graph_exact(self):
        a,b=self.build(1),self.build(2)
        self.assertEqual(runner.fingerprint(a,lambda:None),runner.fingerprint(b,lambda:None))
        _,toc=runner.directory(b,lambda:None)
        self.assertEqual(runner.validate_class_index(b,toc,lambda:None)[0]['sampled_dense_ids'],[0])
        c=self.build(2,edge=b'x'*32)
        self.assertNotEqual(runner.fingerprint(a,lambda:None),runner.fingerprint(c,lambda:None))

    def test_bad_member_rejected(self):
        path=self.build(2,True);_,toc=runner.directory(path,lambda:None)
        with self.assertRaises(RuntimeError):runner.validate_class_index(path,toc,lambda:None)

    def test_corrupt_footer_and_truncation_rejected(self):
        path=self.build(1);path.write_bytes(path.read_bytes()[:-1])
        with self.assertRaises(RuntimeError):runner.directory(path,lambda:None)

    def test_cancellation_checked_during_hash(self):
        path=self.build(1)
        def fail():raise RuntimeError('lease expired')
        with self.assertRaisesRegex(RuntimeError,'lease expired'):runner.fingerprint(path,fail)


if __name__=='__main__':unittest.main()
