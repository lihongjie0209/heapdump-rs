#!/usr/bin/env bash
set -euo pipefail
repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
reference=${VISUALVM_SOURCE:-"$repo/references/visualvm"}
source_dir="$reference/visualvm/libs.profiler/lib.profiler.heap/src"
if [[ ! -d "$source_dir" ]]; then
  printf 'Set VISUALVM_SOURCE to an oracle/visualvm source checkout.\n' >&2
  exit 2
fi
work=$(mktemp -d "${TMPDIR:-/tmp}/heap-parser-reference.XXXXXX")
printf 'Artifacts: %s\n' "$work" >&2
javac -d "$work" "$repo/tools/parser/DumpFixture.java"
java -Xmx64m -XX:+UseSerialGC -cp "$work" DumpFixture "$work/fixture.hprof" >&2
find "$source_dir" -name '*.java' > "$work/sources.txt"
javac -d "$work" @"$work/sources.txt" "$repo/tools/parser/VisualVmReference.java"
mkdir -p "$work/org/graalvm/visualvm/lib/jfluid/heap"
cp "$source_dir/org/graalvm/visualvm/lib/jfluid/heap/Bundle.properties" "$work/org/graalvm/visualvm/lib/jfluid/heap/"
java -Xmx256m -cp "$work" VisualVmReference "$work/fixture.hprof" > "$work/java.json"
cargo run --manifest-path "$repo/Cargo.toml" -p heap-parser --example reference_summary -- "$work/fixture.hprof" > "$work/rust.json"
cargo run --manifest-path "$repo/Cargo.toml" -p heap-parser --example compact_reference_summary -- "$work/fixture.hprof" > "$work/compact.json"
python3 - "$work" <<'PY'
import json, sys
from pathlib import Path
p=Path(sys.argv[1])
a=json.loads((p/'java.json').read_text());b=json.loads((p/'rust.json').read_text());c=json.loads((p/'compact.json').read_text())
for d in [a,b,c]:
    d['fixture_classes'].sort(key=lambda c:c['name'])
    for c in d['fixture_classes']:c['instances'].sort(key=lambda o:int(o['id']))
assert a==b==c,(a,b,c)
print(json.dumps({'status':'pass','classes':a['classes'],'non_class_objects':a['objects'],'fixture_classes':a['fixture_classes']},ensure_ascii=False,indent=2))
PY
