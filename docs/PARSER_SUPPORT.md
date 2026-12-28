# HPROF parser support and limits

The parser is pure Rust. Java/VisualVM below are **development reference tests only**, not runtime dependencies. The parser streams the source through a bounded BufReader; it retains domain metadata/objects/edges in memory, not the whole source file. This is not yet an out-of-core graph importer.

## Implemented format

- JAVA PROFILE 1.0.1 / 1.0.2 / 1.0.3, big-endian records, 4/8-byte identifiers, checked file/record bounds.
- UTF8 (including valid Java modified UTF8), LOAD_CLASS / UNLOAD_CLASS, STACK_FRAME / STACK_TRACE, START_THREAD / END_THREAD.
- HEAP_DUMP and HEAP_DUMP_SEGMENT + HEAP_DUMP_END; separate snapshots are never merged. Unterminated segments fail.
- CLASS_DUMP with constant-pool object refs, signers, protection domain, reserved refs, static fields, superclass/loader refs.
- INSTANCE_DUMP, including derived-to-base field ordering and hidden fields with declaring-class IDs.
- OBJECT_ARRAY_DUMP with distinct element slots and retained null slots in paged reads.
- PRIMITIVE_ARRAY_DUMP for boolean, char, float, double, byte, short, int, long. Payload remains in source for importer paging; Store must copy payload to the self-contained database before publishing it.
- Standard roots UNKNOWN, JNI_GLOBAL, JNI_LOCAL, JAVA_FRAME, NATIVE_STACK, STICKY_CLASS, THREAD_BLOCK, MONITOR_USED, THREAD_OBJECT. Duplicate reasons remain distinct.
- Known Android root extensions 0x89..0x8e / 0x90 and HEAP_DUMP_INFO 0xfe are decoded. **kind=unreachable is a marker, not a real GC root; analyzer must exclude it.** Android primitive-array-no-data 0xc3 is unsupported and fails explicitly.
- Framed allocation/CPU/control records are safely skipped. Unknown framed top-level records are skipped with a warning; unknown unframed heap tags fail, without guessing payload size.
- Cancellation checks at top-level records, periodically in heap/object/array processing and string previews.

Array metadata contract: `kind=object_array|primitive_array`, `primitive_type=boolean|char|float|double|byte|short|int|long`, `file_offset` is the heap subrecord tag byte. Readers revalidate ID/type/length/class before paging. Primitive arrays are assigned their actual dump class by normalized descriptor when present; a labelled synthetic metadata class is used only when absent, never a fabricated heap object.

Object `id` is the original HPROF identifier; source addresses are not assumed stable across dumps. Fields and primitive values use exact textual representations so long/address precision and NaN/infinity are not lost through JSON.

## Reference and size semantics

An instance has an implicit strong `<class>` reference. Class objects retain `<super>`, `<class_loader>`, signers/protection/reserved/constant-pool and static object references. Null references do not create edges. `java.lang.ref.Reference.referent` is labelled weak; same-named application fields remain strong. Soft/phantom/weak categories are currently collapsed into the same non-strong exclusion policy. This is an explicit V1 simplification, not full MAT reference-policy parity.

**All shallow sizes are estimates.** The current layout assumes 12-byte object headers, 16-byte array headers, 4-byte in-heap references and 8-byte alignment. HPROF identifier width does not determine VM reference width. Instance sizes sum inherited fields under this model; class size accounts for statics. The CLASS_DUMP declared instance size remains available in metadata, but is not treated as a universally accurate physical layout. Parent-class field packing, compact object headers, uncompressed references, native/metaspace accounting and collector-specific layout are not inferred. Thus retained sizes based on these estimates are not an exact MAT-size comparison until the layout policies are aligned.

Missing reference targets are retained and counted in one snapshot warning, not fabricated as objects. A real non-live-only JDK21 fixture contains missing targets and VisualVM sees the same underlying object counts; those targets do not prove parser corruption or become roots.

## Strings and thread information

- Legacy char[] plus offset/count and compact Latin1 byte[] are previewed, capped at 4096 storage elements with a trailing ellipsis.
- Compact UTF16 byte[] is decoded only when StringUTF16.HI_BYTE_SHIFT supplies byte order. Otherwise preview is unavailable; original fields/payload stay queryable. The parser does not guess source host byte order from HPROF's big-endian container encoding.
- Thread names from START_THREAD are retained; absent names can be resolved from the actual java.lang.Thread.name field after string previews. ROOT_THREAD_OBJECT can supply serial/object/trace when names are absent, in which case the name is `thread-<serial>`; no full live thread dump is fabricated.

## Verification

`cargo test -p heap-parser` covers 16 groups (all primitives, 4/8 ID, inheritance/static/parallel edges, roots, split/multiple snapshots, every truncated prefix of a fixture, invalid header/tag/segments, weak policy, cancellation/array identity, malformed inheritance, modified UTF8, stack/threads, header versions/unknown framed record, empty/oversized arrays, class metadata references, and legacy/compact string previews).

A real Temurin JDK21 dump generated by tools/parser/DumpFixture.java parsed successfully: 837 classes, 31,568 non-class objects + 837 class objects, 88,243 references, 810 root records in the recorded run. A separately compiled, unmodified VisualVM heap library reports exactly 837 classes and 31,568 non-class objects; fixture-specific instance IDs/counts and signed long min/max values match. This is an executed VisualVM differential check, not MAT performance validation.

The reproducible script tools/parser/validate_java.sh rebuilds the fixture and Java reference adapter and compares it with the Rust reference_summary example. Numbers can vary between JDK/runtime versions. MAT source was read as a second reference; MAT batch was not executed here. No parser-vs-MAT speed or memory claim has been established.

## R2 native-index compact path

The new main-import API is `heap_parser::compact::scan_file_with_control`. The old rich `parse_file` remains intact for the legacy reader and independent differential tests; it is not called by the compact scanner.

- First pass retains original offsets/lengths for UTF8 symbols, not all decoded strings; it validates UTF8 while scanning. Class/field/frame names are decoded at metadata resolution.
- Objects are `ObjectFact` records (address, actual optional class address, source record/payload location, lengths, physical kind, primitive tag, size estimate). Instance fields are not materialized. Primitive payload is skipped rather than converted to text.
- Flattened derived-to-base `FieldLayout` is built once per class. A subsequent instance pass emits only object-valued references, by schema slot, and skips primitive widths. Edge facts use `ReferenceSite` + `EdgeStrength`, never owned display labels.
- Object facts are sorted by original address before return; duplicate addresses fail. Standalone APIs returning `CompactDump` retain object and edge vectors.
- The CLI uses `scan_for_writer`. Each snapshot stages up to 1,048,576 records per object or edge column in memory before spilling that column to a private temporary file. Objects are resolved in input order to preserve edge order, sorted within each chunk and merged in groups of 32 runs, expanding to one merge for 33–128 runs. Temporary columns use checksummed LZ4 blocks. Duplicate addresses fail within or across runs. Heap addresses and file offsets retain all 64 bits. The writer builds class membership during the existing graph-column readback and streams edges into the native index. Temporary encodings are private to this process.
- This bounds staging per column. Metadata, root lists, worker batches, multiple snapshots, class membership, graph indexes and dominator computation still need separate memory. Temporary disk demand includes the raw facts, overlapping merge runs, edge staging and the partially built database. No overall RSS limit is guaranteed.
- `compact::read_fields<R: Read + Seek>` and `compact::read_array<R: Read + Seek>` decode only requested pages. They accept a bounded container-section reader with logical offset zero at the HPROF header. They never reopen an original path. Numeric/float display strings are allocated only for the requested result page, not every imported instance.
- Missing java.lang.Class metadata leaves class objects' `class_address=None`. It does **not** assign the represented class as its own metaclass, which was a legacy fallback. Missing primitive class descriptors also remain `None`, with physical kind/primitive tag retaining display information; no synthetic HPROF addresses are invented.
- Class schemas, static values, roots, frames and thread metadata remain shared. Compact import intentionally does not populate every String preview or infer thread names through instance decoding; those object values remain available on demand from embedded payload.

Verification now includes 26 total parser test groups: the original 16 plus ten compact groups. New facts/edges/roots and lazily decoded fields are compared against the rich legacy oracle for both ID widths; all primitives/null arrays, source removal with in-memory section readers, multiple snapshots, weak references, truncated prefixes, cancellation, tampered metadata, header variants, metadata references, stack/frame contexts and malformed boolean values are covered. The metaclass fallback difference has a dedicated regression. `compact_reference_summary` also matched the previously executed VisualVM reference on the real JDK21 fixture (837 classes / 31,568 non-class objects and exact selected IDs/long values). No million-object memory result is asserted by these functional tests.

### P0 lazy-reader buffer bound

Import scanning keeps its 1MiB buffer. The private buffer for compact field/array pages is now bounded by the checked record extent (`payload_end - record_offset`), capped at 8KiB and at least one byte. A small Node record therefore no longer requests a 1MiB zero-initialized buffer per lazy read. All existing tag/ID/class/offset/length checks remain; a RecordingSource regression checks the requested read sizes for ordinary records, a large array page, null slots and overflow metadata after deleting the original source. Timing gains are measured separately by the coordinator's frozen-binary A/B, not inferred from this test.

### P1 dedicated symbol reader

Compact import opens one additional independent source file and keeps an 8KiB symbol reader for metadata-name resolution. Class/field/layout/frame/thread symbol lookups no longer seek through the 1MiB scan/instance reader. `File::open` is used rather than `File::try_clone`, so both buffered readers have independent OS file offsets. UTF8/MUTF8 validation, record/instance scans, cancellation, ordering and warning behavior are retained. The regression includes forward-resolved symbols separated by more than 1MiB, split/multiple snapshots, non-ASCII metadata, fields, edges and frame/thread metadata compared with the existing rich-parser oracle. Timing and read-sample improvements require the coordinator's separate P1 A/B and are not claimed from unit tests.

### Native writer target-diagnostic completion

`compact::scan_file_with_control` keeps its complete standalone diagnostics and
returns `deferred_reference_warning=None`. The explicit
`compact::scan_file_for_native_storage_with_control` entrypoint skips only the
final per-edge binary-search target-membership pass; object/edge extraction,
ordering, format checks and cancellation paths remain the same. Every snapshot
returns `Some(warnings_insertion_position)` even if it has no dangling targets.
The native writer must finish target counting while assigning dense IDs, insert
its diagnostic at that original position when count>0, and clear the runtime
marker before publication. A caller must not treat deferred facts as having
completed that diagnostic or silently discard the marker. No source-file or
on-disk-format change is introduced by this parser entrypoint.

Differential fixtures cover 4/8-byte IDs, known/missing weak targets, independent
snapshots, original warning ordering, equal object/edge facts and all metadata
after diagnostic completion, plus bad input and immediate/mid-scan cancellation.
The change removes duplicated work; no performance gain is claimed until a
separate frozen-candidate measurement.

### One field by layout ordinal

`compact::read_field(source, header, metadata, object, ordinal: u64)` returns
`Result<Option<HeapValue>, ParseError>` using the same generic Read+Seek source
and record-relative offsets as paging. It shares record tag/ID, represented class,
instance class/payload and boundary validation with `read_fields`. It returns only
the selected typed value; it does not construct a field vector or clone field names.

Instance ordinals follow the shared derived-to-base layout, including distinct
hidden fields; static ordinals use represented-class static fields. Exactly the
field count returns None after validation; larger ordinals remain a bounds error.
Non-instance/class objects return None. Unlike a partial page, a single instance
field validates every layout type width and accumulated width against payload,
including malformed trailing fields, before one target seek/read. It decodes no
unselected values; selected booleans/reference-null/i64 values retain existing
`read_value` checks and exact representation. Existing paging semantics stay
unchanged. Consumers resolve names/hidden-field precedence and ordinals separately.

Regression fixtures compare single-field results with complete pages for4/8-byte
IDs, static/instance fields and hidden inheritance, plus null/i64 extrema and
selected boolean errors. Corrupt prefix/tail types, short trailing payload even
when selecting first field, wrong tag/address/class/offset/length and ordinal
bounds remain errors. No benchmark claim follows from this API change alone.

### Legal MUTF8 constants outside metadata names

The compact scanner validates UTF8/MUTF8 byte structure independently of Unicode
scalar conversion. Unreferenced Java constants may contain isolated UTF16 units
(for example charset lookup tables); these records retain their original source
bytes/offsets and no longer fail an otherwise valid import. No U+FFFD replacement
or lossy name comparison is introduced. Referenced class/field/frame names still
require exactly representable Unicode text and report an explicit error if not.
The legacy rich parser retains its stricter eager String conversion.

Generated regression fixtures cover both ID widths,1/4workers, individual high
and low surrogate constants, a4096-unit charset-style table, exact unchanged
metadata/facts/edges, and continued rejection of malformed encoding and
unrepresentable referenced names. No production dump bytes are committed.
