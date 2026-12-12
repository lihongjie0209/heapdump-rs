#!/usr/bin/env python3
"""Development-only download of the exact optimized static DuckDB release."""
import argparse
import hashlib
import json
from pathlib import Path
import tarfile
import urllib.request

VERSION = '2.0.1'
URL = f'https://github.com/duckdb/duckdb/releases/download/v{VERSION}/duckdb-static-libs-linux-amd64.tar.gz'
SHA256 = '2d5655fd5948dfb0cd16df5fc8f7cdf0b37948374cf0629af995cf4a5e3a4c82'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--destination', type=Path,
                        default=Path(__file__).resolve().parents[2]/'target'/f'duckdb-static-v{VERSION}')
    args = parser.parse_args()
    directory = args.destination.resolve()
    directory.mkdir(parents=True, exist_ok=True)
    archive = directory/'archive.tar.gz'
    if not archive.exists():
        partial = directory/'download.partial'
        try:
            with urllib.request.urlopen(URL, timeout=60) as response, partial.open('wb') as output:
                while chunk := response.read(1024*1024):
                    output.write(chunk)
            partial.replace(archive)
        finally:
            partial.unlink(missing_ok=True)
    with archive.open('rb') as source:
        actual = hashlib.file_digest(source, 'sha256').hexdigest()
    if actual != SHA256:
        raise SystemExit(f'DuckDB static archive digest mismatch: {actual}')
    required = ['libduckdb_static.a', 'libcore_functions_extension.a', 'duckdb_static_extension.h']
    if not all((directory/name).is_file() for name in required):
        with tarfile.open(archive, 'r:gz') as source:
            source.extractall(directory, filter='data')
    if not all((directory/name).is_file() for name in required):
        raise SystemExit('Static archive lacks required core library/header')
    (directory/'provenance.json').write_text(json.dumps({
        'version': VERSION, 'url': URL, 'sha256': SHA256,
        'rust_client': 'duckdb/libduckdb-sys 1.20001.0',
    }, indent=2)+'\n')
    print(directory)


if __name__ == '__main__':
    main()
