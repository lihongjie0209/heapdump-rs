#!/usr/bin/env python3
"""Cross-process CLI invariants. Optional Linux publication fault injection is test-only."""
import argparse
import concurrent.futures
import hashlib
import json
import os
from pathlib import Path
import shutil
import signal
import struct
import subprocess
import tempfile


def fixture(path, number=42):
    def ident(n):
        return struct.pack('>Q', n)
    def record(tag, payload):
        return bytes([tag]) + struct.pack('>II', 0, len(payload)) + payload
    data = b'JAVA PROFILE 1.0.2\0' + struct.pack('>IQ', 8, 0)
    for ident_no, text in [(100, b'example/Node'), (101, b'number')]:
        data += record(1, ident(ident_no) + text)
    data += record(2, struct.pack('>I', 1) + ident(10) + struct.pack('>I', 0) + ident(100))
    klass = bytes([0x20]) + ident(10) + struct.pack('>I', 0) + ident(0) * 6
    klass += struct.pack('>IHHH', 16, 0, 0, 1) + ident(101) + bytes([10])
    obj = bytes([0x21]) + ident(9007199254740993) + struct.pack('>I', 0) + ident(10)
    obj += struct.pack('>I', 4) + struct.pack('>i', number)
    path.write_bytes(data + record(0x0c, klass + obj + bytes([0xff]) + ident(9007199254740993)))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--binary', type=Path, required=True)
    parser.add_argument('--fault-publication', action='store_true')
    args = parser.parse_args()
    binary = args.binary.resolve()
    work = Path(tempfile.mkdtemp(prefix='heap-cli-review-'))
    cat = work / 'catalog'
    checks = {}
    fixture(work / 'a.hprof')
    shutil.copyfile(work / 'a.hprof', work / 'b.hprof')
    def run(catalog, *arguments, env=None):
        p = subprocess.run([str(binary), '--catalog-dir', str(catalog), '--format', 'json',
                            '--quiet', *map(str, arguments)], capture_output=True, text=True, env=env, timeout=120)
        try:
            data = json.loads(p.stdout)
        except json.JSONDecodeError:
            data = {'stdout': p.stdout, 'stderr': p.stderr}
        return p.returncode, data
    def digest(path):
        return hashlib.sha256(Path(path).read_bytes()).hexdigest()
    code, imported = run(cat, 'import', work / 'a.hprof', '--name', 'first')
    assert code == 0, imported
    database = Path(imported['data']['dump']['database_path'])
    code, result = run(cat, 'import', work / 'b.hprof', '--name', 'second', '--output', work / 'requested.duckdb')
    accepted = code != 0 or (result['data']['dump']['name'] == 'second' and (work / 'requested.duckdb').is_file())
    checks['reuse_does_not_silently_ignore_explicit_options'] = {'pass': accepted, 'exit': code, 'response': result}
    code, result = run(cat, 'object', database, '--id', '9007199254740993')
    checks['high_address_precision'] = {'pass': code == 0 and result['data']['id'] == '9007199254740993'}
    parallel = work / 'parallel'
    for i in range(20):
        shutil.copyfile(database, work / f'copy-{i}.duckdb')
    with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
        outcomes = list(pool.map(lambda i: run(parallel, 'register', work / f'copy-{i}.duckdb', '--name', f'p-{i}'), range(20)))
    code, result = run(parallel, 'list')
    checks['parallel_catalog_updates_preserve_all_entries'] = {
        'pass': code == 0 and len(result['data']['items']) == 20 and all(code == 0 for code, _ in outcomes)}
    old = digest(database)
    (work / 'bad.hprof').write_text('bad')
    code, result = run(cat, 'import', work / 'bad.hprof', '--output', database, '--force')
    checks['parse_failure_preserves_old_database'] = {'pass': code != 0 and old == digest(database)}
    corrupt = work / 'corrupt'
    corrupt.mkdir()
    (corrupt / 'catalog.json').write_text('{broken')
    code, _ = run(corrupt, 'list')
    checks['corrupt_catalog_not_replaced'] = {'pass': code != 0 and (corrupt / 'catalog.json').read_text() == '{broken'}
    code, _ = run(corrupt, 'info', database)
    checks['standalone_database_works_without_valid_catalog'] = {'pass': code == 0}
    with (work / 'huge.hprof').open('wb') as f:
        # A sparse object array keeps both parsing and copying cancellable.
        count = 64 * 1024 * 1024
        f.write(b'JAVA PROFILE 1.0.2\0' + struct.pack('>IQ', 8, 0))
        f.write(struct.pack('>BIIBQIIQ', 0x0c, 0, 25 + 8 * count, 0x22, 1, 0, count, 2))
        f.truncate(f.tell() + count * 8)
    process = subprocess.Popen([str(binary), '--catalog-dir', str(cat), '--format', 'json', 'import',
                                str(work / 'huge.hprof'), '--output', str(database), '--force'],
                               stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    first_line = process.stderr.readline()
    process.send_signal(signal.SIGINT)
    stdout, stderr = process.communicate(timeout=20)
    checks['cancel_hash_preserves_old_database'] = {
        'pass': process.returncode == 130 and digest(database) == old,
        'exit': process.returncode, 'response': stdout, 'progress': first_line}
    if args.fault_publication:
        c = work / 'fail_catalog.c'
        c.write_text(r'''#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <string.h>
static int fail(const char*p){size_t n=strlen(p);return n>=12&&strcmp(p+n-12,"catalog.json")==0;}
int rename(const char*a,const char*b){if(fail(b)){errno=EACCES;return -1;}int(*next)(const char*,const char*)=dlsym(RTLD_NEXT,"rename");return next(a,b);}
int renameat(int afd,const char*a,int bfd,const char*b){if(fail(b)){errno=EACCES;return -1;}int(*next)(int,const char*,int,const char*)=dlsym(RTLD_NEXT,"renameat");return next(afd,a,bfd,b);}
''')
        library = work / 'fail_catalog.so'
        subprocess.run(['gcc', '-shared', '-fPIC', '-o', str(library), str(c), '-ldl'], check=True)
        env = os.environ.copy()
        env['LD_PRELOAD'] = str(library)
        old = digest(database)
        catalog_before = (cat / 'catalog.json').read_bytes()
        code, result = run(cat, 'import', work / 'a.hprof', '--force', env=env)
        checks['failed_catalog_publication_restores_old_database'] = {
            'pass': code != 0 and digest(database) == old and (cat / 'catalog.json').read_bytes() == catalog_before,
            'exit': code, 'response': result}
        to_delete = work / 'delete.duckdb'
        shutil.copyfile(database, to_delete)
        deletion_cat = work / 'deletion-catalog'
        assert run(deletion_cat, 'register', to_delete, '--name', 'delete-me')[0] == 0
        before = (deletion_cat / 'catalog.json').read_bytes()
        code, result = run(deletion_cat, 'remove', 'delete-me', '--delete-database', env=env)
        checks['failed_unregister_restores_database'] = {
            'pass': code != 0 and to_delete.exists() and (deletion_cat / 'catalog.json').read_bytes() == before,
            'exit': code, 'response': result}
    report = {'artifacts': str(work), 'checks': checks}
    (work / 'review.json').write_text(json.dumps(report, indent=2))
    print(json.dumps(report, indent=2))
    raise SystemExit(0 if all(c['pass'] for c in checks.values()) else 1)


if __name__ == '__main__':
    main()
