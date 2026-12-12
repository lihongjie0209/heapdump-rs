#!/usr/bin/env python3
"""Fetch a pinned official MAT distribution for development-only comparison."""
import argparse
import hashlib
import json
from pathlib import Path
import urllib.request
import zipfile

VERSION = '1.17.0.20260601'
ARCHIVE = f'MemoryAnalyzer-{VERSION}-linux.gtk.x86_64.zip'
URL = f'https://download.eclipse.org/mat/1.17.0/rcp/{ARCHIVE}'
SHA256 = 'e1ea80a7984d411e4c4d7dfbab092da9255f7b772d681a256a61049bcc883767'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--destination', type=Path, default=Path(__file__).resolve().parents[2] / 'references' / 'mat-1.17.0')
    args = parser.parse_args()
    destination = args.destination.resolve()
    destination.parent.mkdir(parents=True, exist_ok=True)
    archive = destination.parent / ARCHIVE
    if not archive.exists():
        temporary = archive.with_suffix('.partial')
        with urllib.request.urlopen(URL, timeout=60) as response, temporary.open('wb') as output:
            while chunk := response.read(1024 * 1024):
                output.write(chunk)
        temporary.replace(archive)
    digest = hashlib.file_digest(archive.open('rb'), 'sha256').hexdigest()
    if digest != SHA256:
        raise SystemExit(f'Archive SHA256 mismatch: {digest}; expected {SHA256}')
    home = destination / 'mat'
    if not (home / 'ParseHeapDump.sh').exists():
        destination.mkdir(parents=True, exist_ok=True)
        with zipfile.ZipFile(archive) as source:
            for member in source.infolist():
                resolved = (destination / member.filename).resolve()
                if not resolved.is_relative_to(destination):
                    raise SystemExit('Invalid path in MAT archive')
            source.extractall(destination)
            # Python extraction does not preserve executable Unix permissions.
            for member in source.infolist():
                permission = member.external_attr >> 16
                if permission:
                    (destination / member.filename).chmod(permission)
    provenance = {'version': VERSION, 'url': URL, 'sha256': digest, 'archive': str(archive), 'mat_home': str(home)}
    (destination / 'download.json').write_text(json.dumps(provenance, indent=2) + '\n')
    print(home)


if __name__ == '__main__':
    main()
