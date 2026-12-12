#!/usr/bin/env python3
"""Publish only after verifying every uploaded draft asset byte-for-byte."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import tomllib

TARGETS = {'x86_64-unknown-linux-musl', 'aarch64-unknown-linux-musl', 'aarch64-apple-darwin', 'x86_64-pc-windows-msvc'}

def sha(path):
    with path.open('rb') as file:
        return hashlib.file_digest(file, 'sha256').hexdigest()

def gh(*args, **kwargs):
    return subprocess.run(['gh', *args], check=True, text=True, **kwargs)

def main():
    root = Path(__file__).resolve().parents[2]
    version = tomllib.loads((root/'Cargo.toml').read_text())['workspace']['package']['version']
    tag = os.environ['RELEASE_TAG']
    if tag != 'v'+version:
        raise RuntimeError('release tag/version mismatch')
    commit = subprocess.check_output(['git', 'rev-parse', 'HEAD'], text=True).strip()
    dist = root/'dist'
    builds = [json.loads(p.read_text()) for p in sorted(dist.glob('*.build.json'))]
    if {b['target'] for b in builds} != TARGETS or len(builds) != len(TARGETS):
        raise RuntimeError('missing or duplicate release targets')
    for build in builds:
        if build['version'] != version or build['tag'] != tag or build['commit'] != commit:
            raise RuntimeError('mixed version/commit artifacts')
        if sha(dist/build['archive']) != build['archive_sha256']:
            raise RuntimeError('archive checksum mismatch')
    manifest = dist/'release-manifest.json'
    manifest.write_text(json.dumps(dict(version=version, tag=tag, commit=commit, artifacts=builds), indent=2)+'\n')
    assets = [dist/b['archive'] for b in builds] + [manifest]
    sums = dist/'SHA256SUMS'
    sums.write_text(''.join(f'{sha(path)}  {path.name}\n' for path in sorted(assets)))
    assets.append(sums)
    current = subprocess.run(['gh', 'release', 'view', tag, '--json', 'isDraft'], capture_output=True, text=True)
    if current.returncode:
        notes = root/'docs/releases'/f'{version}.md'
        notes_args = ['--notes-file', str(notes)] if notes.is_file() else ['--generate-notes']
        gh('release', 'create', tag, '--verify-tag', '--draft', '--title', version, *notes_args)
        draft = True
    else:
        draft = json.loads(current.stdout)['isDraft']
    if draft:
        gh('release', 'upload', tag, *map(str, assets), '--clobber')
    with tempfile.TemporaryDirectory(prefix='heapdump-upload-verify-') as directory:
        for path in assets:
            gh('release', 'download', tag, '--pattern', path.name, '--dir', directory)
            if sha(Path(directory)/path.name) != sha(path):
                raise RuntimeError(f'uploaded asset differs: {path.name}')
    if draft:
        gh('release', 'edit', tag, '--draft=false', '--latest')
    gh('release', 'view', tag, '--json', 'url,isDraft,assets')

if __name__ == '__main__':
    main()
