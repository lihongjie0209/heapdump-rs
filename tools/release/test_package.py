import json
from pathlib import Path
import tempfile
import unittest
import package

class LicensePackaging(unittest.TestCase):
    def test_shipped_license_is_used_without_a_fallback(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root/'LICENSE-MIT').write_text('original notice')
            paths = package.license_paths(dict(name='example', version='1', manifest_path=str(root/'Cargo.toml')))
            self.assertEqual(paths, {root/'LICENSE-MIT'})

    def test_known_workspace_fallback_keeps_declaration_and_permission(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root/'.cargo_vcs_info.json').write_text(json.dumps(dict(git=dict(sha1='b4167b582b2f75f9a1be75495c41b765344fd03c'))))
            dependency = dict(name='block2',version='0.6.2',license='MIT',manifest_path=str(root/'Cargo.toml'))
            paths = package.license_paths(dependency)
            self.assertEqual({p.name for p in paths}, {'block2-0.6.2.md','MIT.txt'})
            self.assertTrue(any('Permission is hereby granted' in p.read_text() for p in paths))
            (root/'.cargo_vcs_info.json').write_text(json.dumps(dict(git=dict(sha1='wrong'))))
            with self.assertRaises(RuntimeError):package.license_paths(dependency)

    def test_unknown_missing_license_is_not_silently_skipped(self):
        with tempfile.TemporaryDirectory() as directory:
            with self.assertRaises(RuntimeError):
                package.license_paths(dict(name='unknown',version='1',manifest_path=str(Path(directory)/'Cargo.toml')))

if __name__=='__main__':unittest.main()
