#!/usr/bin/env python3
"""Exercise the actual packaged executable in quick and portable modes without Java."""
import argparse
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile
import tomllib

NODE = 9007199254740993

def fixture(path):
    ident = lambda n: struct.pack('>Q', n)
    def record(tag, payload):
        return bytes([tag]) + struct.pack('>II', 0, len(payload)) + payload
    data = b'JAVA PROFILE 1.0.2\0' + struct.pack('>IQ', 8, 0)
    for number, text in [(100, b'example/Node'), (101, b'number')]:
        data += record(1, ident(number) + text)
    data += record(2, struct.pack('>I', 1) + ident(10) + struct.pack('>I', 0) + ident(100))
    klass = b'\x20' + ident(10) + struct.pack('>I', 0) + ident(0) * 6
    klass += struct.pack('>IHHH', 16, 0, 0, 1) + ident(101) + b'\x0a'
    obj = b'\x21' + ident(NODE) + struct.pack('>I', 0) + ident(10)
    obj += struct.pack('>Ii', 4, 42)
    path.write_bytes(data + record(0x0c, klass + obj + b'\xff' + ident(NODE)))

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, required=True)
    parser.add_argument('--expected-version')
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    env = dict(os.environ, PATH='/nonexistent', JAVA_HOME='/nonexistent')
    version = subprocess.check_output([str(binary), '--version'], env=env, text=True).strip()
    expected = args.expected_version or tomllib.loads((Path(__file__).resolve().parents[2]/'Cargo.toml').read_text())['workspace']['package']['version']
    if version != 'heapdump '+expected:
        raise RuntimeError(f'unexpected version: {version}')
    with tempfile.TemporaryDirectory(prefix='heapdump-release-') as directory:
        root = Path(directory)
        source, database = root/'source.hprof', root/'source.heap'
        fixture(source)
        def run(catalog, *arguments):
            result = subprocess.run([str(binary), '--catalog-dir', str(catalog), '--format', 'json', '--quiet', *map(str, arguments)], cwd=root, env=env, text=True, capture_output=True, timeout=60)
            if result.returncode:
                raise RuntimeError(f'{arguments[0]} failed: {result.stdout} {result.stderr}')
            value = json.loads(result.stdout)
            if value.get('code') != 'OK':
                raise RuntimeError(f'invalid response: {value}')
            return value['data']
        imported = run(root/'catalog', 'import', source, '--output', database, '--name', 'smoke')
        assert imported['reused'] is False
        assert run(root/'catalog', 'import', source)['reused'] is True
        assert database.read_bytes()[:8] == b'RHEAP006'
        assert run(root/'catalog', 'info', database)['storage_mode'] == 'quick-index'
        quick = run(root/'catalog', 'query', database, '--oql', 'SELECT n.number AS number FROM example.Node n')
        assert quick['items'] == [{'number': '42'}], quick
        database = root/'portable.heap'
        assert run(root/'catalog', 'import', source, '--output', database, '--standalone')['reused'] is False
        for index, flags in enumerate([
            ['--copy-first', '--parse-threads', '2'],
            ['--parallel-import', '--parse-threads', '2'],
        ]):
            alternate = root/f'mode-{index}.heap'
            result = run(root/f'mode-catalog-{index}', 'import', source, '--output', alternate, *flags)
            assert result['reused'] is False
            assert alternate.read_bytes() == database.read_bytes(), flags
        source.unlink()
        isolated = root/'isolated'; isolated.mkdir()
        moved = isolated/'snapshot.heap'; shutil.move(str(database), moved)
        catalog = root/'empty-catalog'
        assert moved.read_bytes()[:8] == b'RHEAP005'
        info = run(catalog, 'info', moved)
        assert int(info['snapshot_count']) == 1
        assert int(run(catalog, 'summary', moved)['object_count']) == 2
        histogram = run(catalog, 'histogram', moved)
        assert any(row['class_name'] == 'example.Node' and int(row['count']) == 1 for row in histogram['items'])
        result = run(catalog, 'query', moved, '--oql', 'SELECT n.@objectAddress AS address, n.number AS number FROM example.Node n WHERE n.number = 42')
        assert result['items'] == [{'address': str(NODE), 'number': '42'}], result
        assert result['truncated'] is False
        assert set(path.name for path in isolated.iterdir()) == {'snapshot.heap'}
    print(json.dumps({'version': version, 'source_free_reopen': True, 'exact_high_address': str(NODE), 'status': 'pass'}))

if __name__ == '__main__':
    main()
