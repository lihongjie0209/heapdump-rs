#!/usr/bin/env python3
"""Compare two heapdump executables on an identical, ephemeral HPROF fixture."""

import argparse
import difflib
import hashlib
import json
from pathlib import Path
from struct import pack
import subprocess
import tempfile

LEFT, RIGHT, ORPHAN = 0x100, 0x200, 0x300
A, B = 0x400, 0x500
FIRST = 0x100001000
COUNT = 512
SHARED, ROOTED, DEAD = FIRST + COUNT, FIRST + COUNT + 1, FIRST + COUNT + 2


def fixture(extra_leaves=0):
    def record(tag, data):
        return pack(">BII", tag, 0, len(data)) + data

    dump = bytearray(b"JAVA PROFILE 1.0.2\0" + pack(">IQ", 8, 0))
    names = ["java/lang/Object", "example/Node", "[Ljava/lang/Object;", "[B", "payload"]
    for index, name in enumerate(names, 1):
        dump += record(1, pack(">Q", index) + name.encode())
    heap = bytearray()
    for index in range(1, 5):
        dump += record(2, pack(">IQIQ", index, index * 16, 0, index))
        node = index == 2
        # CLASS_DUMP with no constants or static fields.
        heap += pack(">BQI6QIHHH", 0x20, index * 16, 0, 16 if index > 1 else 0,
                     0, 0, 0, 0, 0, 8 if node else 0, 0, 0, int(node))
        if node:
            heap += pack(">QB", 5, 2)
    for root in (LEFT, RIGHT, ROOTED):
        heap += pack(">BQ", 0xff, root)
    for owner, target in ((LEFT, A), (RIGHT, B), (ORPHAN, DEAD)):
        heap += pack(">BQIQIQ", 0x21, owner, 0, 32, 8, target)
    # Repeated edges, a null slot, a cross-root leaf and a directly rooted leaf.
    for array, parity, extra in ((A, 0, [FIRST, 0, SHARED, ROOTED]), (B, 1, [SHARED])):
        ids = list(range(FIRST + parity, FIRST + COUNT, 2)) + extra
        added = extra_leaves if array == B else 0
        heap += pack(">BQIIQ", 0x22, array, 0, len(ids) + added, 48)
        heap += pack(f">{len(ids)}Q", *ids)
        for address in range(DEAD + 1, DEAD + added + 1):
            heap += pack(">Q", address)
    for address in range(DEAD + extra_leaves, DEAD, -1):
        heap += pack(">BQIIB", 0x23, address, 0, 0, 8)
    for address in range(DEAD, FIRST - 1, -1):
        payload = bytes((address + i) % 256 for i in range(address % 31))
        heap += pack(">BQIIB", 0x23, address, 0, len(payload), 8) + payload
    return bytes(dump + record(0x1c, heap) + record(0x2c, b""))


def collect(binary, folder, content, extra_leaves=0):
    def run(*args):
        result = subprocess.run(
            [binary, "--catalog-dir", folder, "--format", "json", "--quiet", *args],
            capture_output=True, text=True, timeout=300 if extra_leaves else 30,
        )
        if result.returncode:
            raise RuntimeError(f"{binary} {args}: {result.stderr} {result.stdout}")
        envelope = json.loads(result.stdout)
        if envelope["code"] != "OK":
            raise RuntimeError(f"{args}: {envelope}")
        return envelope["data"]

    folder.mkdir()
    source = folder / "test.hprof"
    source.write_bytes(content)
    run("import", source, "--name", "test")
    source.unlink()

    results = {}

    def check(label, command, *args):
        data = run(command, "test", *args)
        # Exclude backend identification and query execution cost only.
        if command == "summary":
            data.pop("storage_format", None)
        if command == "query":
            data.pop("scanned_rows", None)
        results[label] = data
        return data

    for command in ("summary", "roots", "histogram", "dominators"):
        check(command, command, "--limit", "1000")
    if not extra_leaves:
        check("weak-summary", "summary", "--include-weak")
    else:
        # Keep the large run on the persisted analysis path.
        last = str(DEAD + extra_leaves)
        check("last-object", "object", "--id", last)
        check("last-path", "path", "--id", last)
        check("last-refs", "refs", "--id", last, "--direction", "in")
        check("large-owner", "object", "--id", str(B))
        if (results["last-object"]["dominator_id"] != str(B)
                or int(results["summary"]["object_count"]) != COUNT + 12 + extra_leaves):
            raise RuntimeError("missing additional leaves")
    check("children", "dominators", "--parent-id", str(A), "--offset", "5")
    check("fields", "fields", "--id", str(LEFT))
    check("instances", "instances", "--class-id", "64", "--limit", "1000")
    check("array-tail", "array", "--id", str(A), "--start", "254")
    for address in (LEFT, A, FIRST, FIRST + 1, SHARED, ROOTED, DEAD):
        target = ("--id", str(address))
        for command in ("object", "path"):
            check(f"{command}-{address}", command, *target)
        for direction in ("in", "out"):
            check(f"refs-{direction}-{address}", "refs", *target,
                  "--direction", direction, "--limit", "1000")
        if address >= FIRST:
            check(f"array-{address}", "array", *target)

    check("oql", "query", "--oql",
          "SELECT n.payload, n.@retainedHeapSize AS retained FROM example.Node n")
    for table, order in (("objects", "id"), ("dominators", "object_id"), ("refs", "seq")):
        if extra_leaves:
            # All original objects precede the additional leaves in address order.
            # Cap SQL scans and compare the far end separately by address above.
            sql = f"SELECT * FROM {table} LIMIT {COUNT + 10 if table == 'dominators' else 1000}"
        else:
            sql = f"SELECT * FROM {table} ORDER BY {order}"
        page = check(f"sql-{table}", "query", "--sql", sql, "--limit", "1000")
        if page["truncated"]:
            page = check(f"sql-{table}-tail", "query", "--sql", sql,
                         "--limit", "1000", "--offset", page["next_offset"])
        if page["truncated"]:
            raise RuntimeError(f"incomplete {table} comparison")
    if not extra_leaves:
        check("weak-dom", "query", "--include-weak", "--sql",
              "SELECT * FROM dominators ORDER BY object_id", "--limit", "1000")

    # Ensure a self-comparison cannot pass on an empty or malformed fixture.
    rows = results["sql-dominators"]["items"]
    parents = {int(row["object_id"]): row["parent_id"] for row in rows}
    if (len(parents) != COUNT + 10 or DEAD in parents
            or parents[SHARED] is not None or parents[ROOTED] is not None
            or any(parents[FIRST + i] != str(B if i % 2 else A) for i in range(COUNT))):
        raise RuntimeError("unexpected fixture dominator tree")
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("--large", action="store_true",
                        help="add 2^20 primitive leaves to trigger object spill and staged analysis")
    args = parser.parse_args()
    extra_leaves = 1 << 20 if args.large else 0
    content = fixture(extra_leaves)
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        before = collect(args.baseline.resolve(), root / "baseline", content, extra_leaves)
        after = collect(args.candidate.resolve(), root / "candidate", content, extra_leaves)

    def lines(result):
        return json.dumps(result, sort_keys=True, indent=2).splitlines()

    changed = sorted(key for key in before.keys() | after.keys()
                     if before.get(key) != after.get(key))
    if changed:
        key = changed[0]
        diff = difflib.unified_diff(lines(before.get(key)), lines(after.get(key)),
                                    "baseline", "candidate", lineterm="")
        raise SystemExit(f"Changed checks {changed}\nFirst difference ({key})\n"
                         + "\n".join(list(diff)[:60]))
    print(f"PASS {len(before)} checks, fixture SHA256 {hashlib.sha256(content).hexdigest()}")


if __name__ == "__main__":
    main()
