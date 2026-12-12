#!/usr/bin/env python3
"""Build a versioned archive with dependency license texts and checksums."""
import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[2]

def digest(path):
    with path.open('rb') as file:
        return hashlib.file_digest(file, 'sha256').hexdigest()

def license_paths(dependency):
    base = Path(dependency['manifest_path']).parent
    paths = {p for p in base.iterdir() if p.is_file() and p.name.upper().startswith(('LICENSE', 'COPYING', 'NOTICE'))}
    if dependency.get('license_file'):
        paths.add(base/dependency['license_file'])
    if paths:
        return paths
    # objc2's published crates link a workspace license declaration that is not
    # included in the crate archive. Pin the exact upstream revision, retain its
    # statement, and include the standard MIT permission text without inventing
    # copyright notices or silently omitting the license.
    fallback_root = ROOT/'tools/release/licenses'
    records = json.loads((fallback_root/'sources.json').read_text())
    row = next((r for r in records if (r['name'], r['version']) == (dependency['name'], dependency['version'])), None)
    if row is None:
        raise RuntimeError(f"missing license text: {dependency['name']}")
    vcs = json.loads((base/'.cargo_vcs_info.json').read_text())
    if vcs['git']['sha1'] != row['commit'] or 'MIT' not in dependency.get('license', ''):
        raise RuntimeError('license fallback upstream revision/license mismatch')
    for field, checksum in [('file', 'sha256'), ('permission_file', 'permission_sha256')]:
        path = fallback_root/row[field]
        if digest(path) != row[checksum]:
            raise RuntimeError('license fallback checksum mismatch')
        paths.add(path)
    return paths

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--target', required=True)
    parser.add_argument('--tag', required=True)
    parser.add_argument('--binary', type=Path, required=True)
    parser.add_argument('--output', type=Path, default=Path('dist'))
    args = parser.parse_args()
    version = tomllib.loads((ROOT/'Cargo.toml').read_text())['workspace']['package']['version']
    if args.tag != 'v'+version:
        raise RuntimeError('tag must match Cargo workspace version')
    commit = subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=ROOT, text=True).strip()
    epoch = int(subprocess.check_output(['git', 'show', '-s', '--format=%ct', 'HEAD'], cwd=ROOT, text=True))
    binary = args.binary.resolve(strict=True)
    name = 'heapdump.exe' if 'windows' in args.target else 'heapdump'
    stem = f'heapdump-{args.tag}-{args.target}'
    output = args.output.resolve(); output.mkdir(parents=True, exist_ok=True)
    metadata = json.loads(subprocess.check_output(['cargo', 'metadata', '--format-version', '1', '--locked', '--filter-platform', args.target], cwd=ROOT))
    with tempfile.TemporaryDirectory(prefix='heapdump-package-') as directory:
        package = Path(directory)/stem; package.mkdir()
        shutil.copy2(binary, package/name)
        (package/name).chmod(0o755)
        for relative in ['README.md', 'LICENSE', 'NOTICE', 'docs/CLI.md', 'docs/QUERY.md']:
            destination = package/relative; destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT/relative, destination)
        licenses = ['# Third-party Rust dependency licenses\n']
        for dependency in sorted(metadata['packages'], key=lambda p: (p['name'], p['version'])):
            if not dependency.get('source'):
                continue
            licenses.append(f"\n## {dependency['name']} {dependency['version']}\n\nSPDX: {dependency.get('license') or 'See license text'}\n")
            paths = license_paths(dependency)
            for index, path in enumerate(sorted(paths)):
                raw_license = package/'licenses'/f"{dependency['name']}-{dependency['version']}"/f'{index}-{path.name}'
                raw_license.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(path, raw_license)
                licenses.append(f'\n### {path.name}\n\n```text\n'+path.read_text(encoding='utf-8', errors='replace')+'\n```\n')
        (package/'THIRD_PARTY_LICENSES.md').write_text(''.join(licenses), encoding='utf-8')
        info = dict(version=version, tag=args.tag, target=args.target, commit=commit, binary=name, binary_sha256=digest(package/name), rustc=subprocess.check_output(['rustc', '--version'], text=True).strip())
        (package/'BUILD_INFO.json').write_text(json.dumps(info, indent=2)+'\n', encoding='utf-8')
        if 'windows' in args.target:
            archive = output/(stem+'.zip')
            with zipfile.ZipFile(archive, 'w', compression=zipfile.ZIP_DEFLATED) as target:
                for path in sorted(package.rglob('*')):
                    if path.is_file():
                        item = zipfile.ZipInfo(str(path.relative_to(package.parent)).replace(os.sep, '/'), time.gmtime(epoch)[:6])
                        item.compress_type = zipfile.ZIP_DEFLATED
                        item.external_attr = (0o755 if path.name == name else 0o644) << 16
                        target.writestr(item, path.read_bytes())
        else:
            archive = output/(stem+'.tar.gz')
            def normalize(item):
                item.uid = item.gid = 0; item.uname = item.gname = ''; item.mtime = epoch
                return item
            with archive.open('wb') as raw, gzip.GzipFile(filename='', mode='wb', fileobj=raw, mtime=0) as compressed, tarfile.open(fileobj=compressed, mode='w') as target:
                target.add(package, arcname=stem, filter=normalize)
        info.update(archive=archive.name, archive_sha256=digest(archive))
        (output/(stem+'.build.json')).write_text(json.dumps(info, indent=2)+'\n', encoding='utf-8')
        # Validate the archive's executable, not only the build directory binary.
        unpacked = Path(directory)/'unpacked'; unpacked.mkdir()
        if archive.suffix == '.zip':
            with zipfile.ZipFile(archive) as target: target.extractall(unpacked)
        else:
            with tarfile.open(archive) as target: target.extractall(unpacked, filter='data')
        subprocess.run([sys.executable, str(ROOT/'tools/release/smoke.py'), '--binary', str(unpacked/stem/name), '--expected-version', version], check=True)
        print(json.dumps(info, indent=2))

if __name__ == '__main__':
    main()
