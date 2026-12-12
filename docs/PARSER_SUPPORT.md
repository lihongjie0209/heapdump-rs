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
