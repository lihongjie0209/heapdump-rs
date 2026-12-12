import unittest
from memory_parse_ab import OBJECTS,EDGES,semantic,validate_measurement

class ProbeTests(unittest.TestCase):
    def good(self):return dict(scope='parser+resolve only; no writer/indexes/dominators/import',header={'id_size':8},snapshots=[dict(objects=OBJECTS,edges=EDGES,object_sha256='a'*64,edge_sha256='b'*64,metadata_sha256='c'*64,deferred_reference_warning=3,object_type_bytes=80,edge_type_bytes=40,object_capacity=42)])
    def test_layout_and_capacity_are_not_semantic_normalization(self):
        a=self.good();b=self.good();b['snapshots'][0].update(object_type_bytes=64,edge_type_bytes=24,object_capacity=48)
        self.assertEqual(semantic(a),semantic(b))
    def test_counts_and_complete_digests_are_required(self):
        for changes in [dict(objects=OBJECTS-1),dict(objects=True),dict(edges=EDGES-1),dict(object_sha256='a'),dict(edge_sha256=None)]:
            item=self.good();item['snapshots'][0].update(changes)
            with self.subTest(changes=changes),self.assertRaises(RuntimeError):semantic(item)
    def test_missing_warning_slot_rejected(self):
        item=self.good();del item['snapshots'][0]['deferred_reference_warning']
        with self.assertRaises(RuntimeError):semantic(item)

class MeasurementTests(unittest.TestCase):
    def good(self):return dict(scan_seconds=1.0,canonical_hash_seconds=0.5,rss_after_scan=dict(VmRSS_kib=100,VmHWM_kib=101),snapshots=[dict(objects=OBJECTS,edges=EDGES,object_capacity=OBJECTS,edge_capacity=EDGES)])
    def test_real_measurement_shape(self):validate_measurement(self.good())
    def test_nonfinite_negative_and_invalid_memory_rejected(self):
        for change in [dict(scan_seconds=float('nan')),dict(scan_seconds=-1),dict(scan_seconds=True),dict(rss_after_scan=dict(VmRSS_kib=100,VmHWM_kib=99)),dict(rss_after_scan={})]:
            with self.subTest(change=change),self.assertRaises(RuntimeError):validate_measurement(self.good()|change)
        value=self.good();value['snapshots'][0]['object_capacity']=OBJECTS-1
        with self.assertRaises(RuntimeError):validate_measurement(value)

if __name__=='__main__':unittest.main()
