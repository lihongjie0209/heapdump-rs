# Direct typed field reads: single speed candidate

Base0d32e2c (product1eb2c03). This change removes the instance-field
`raw -> HeapValue(type_name:String,value:String) -> Scalar parse` roundtrip.
It does not change file format, literal evaluation/caching, class pages, page
cache capacity, graph construction, query IR or the query-executor API.

## Approved parser/snapshot boundary

`heap_parser::compact::FieldScalar` has Reference(u64), Boolean(bool), Char(u16),
Byte(i8), Short(i16), Int(i32), Long(i64), Float(f32), Double(f64), Stored(HeapValue).
`read_field_scalar(source,header,metadata,object,ordinal)` returns one optional
value. Class objects return Stored metadata values, instances decode machine
values, and other object kinds return None, exactly matching prior kind scope.
It uses the same validated header/tag/address/class/payload offsets and length,
full instance-layout type/width/bounds validation and selected-value boolean
validation as the prior ordinal reader. Ordinal==count returns None after its
corresponding checks; >count is an error. Only the selected value is decoded;
contents of unrelated boolean fields do not acquire a new validation policy.

The old `read_field` delegates to this common path and calls
`FieldScalar::into_heap_value`, preserving its type names and value strings.
`read_fields` full-page decoding remains independent and unchanged, providing
an oracle for the new typed conversion. Stored static values are not guessed
or reparsed by the parser, including arbitrary unknown type names; NativeSource
still reports the same Unsupported error for those values.

`ObjectHandle::field_scalar` constructs the same bounded embedded-source reader
as field_value. Its handle remains bound to one file and snapshot, with no
public constructor accepting forged facts. Existing JSON fields/array APIs
continue to use legacy HeapValue values. NativeSource maps the typed selected
value directly into Scalar; full-width references, signed extremes and boolean
values avoid formatting/parsing. Char remains the existing numeric UTF-16 code
unit text, including unpaired surrogates. Raw parser float values retain all bits.
For query evaluation NaN payload/sign is canonicalized to the same f32::NAN or
f64::NAN that the old string roundtrip produced; finite values, negative zero,
infinities and IEEE/exact comparison policies remain unchanged.

## Verification actually executed

- All144 workspace tests pass,1 intentionally ignored prior address-map micro.
- Full-workspace all-target Clippy -D warnings and owned rustfmt checks pass.
- New parser tests cover both4/8-byte IDs, every primitive, null/full-u64
  references, i64 min/max, UTF-16 numeric text, finite/subnormal/negative-zero/
  infinity and signed/payload NaNs. Typed bits and conversion back to HeapValue
  are compared against the unchanged full-page reader.
- Corrupted header/facts, unknown prefix/tail type, short/overflowing payload,
  selected invalid boolean, unchanged unrelated-boolean scope and ordinal/kind
  bounds retain their errors. Static known and unknown metadata is preserved.
- Existing independent-file, cross-snapshot/hidden-field and corrupted-record
  snapshot tests exercise the typed handle bridge in addition to legacy paths.
- Native mapper tests compare direct Scalars with the former string parser,
  including exact IEEE bits after query normalization and static Unsupported.
- A new real CLI fixture verifies every primitive projection, full-u64 reference,
  negative-zero sign and NaN JSON, char surrogate numeric text, static infinity,
  and legacy full fields after original source removal. Existing precision,
  wildcard, field-chain/cycle, context, budget and cancellation tests still pass.

The full final workspace log is retained in evidence/workspace-tests.log and
hashed in evidence/manifest.json. No timing, allocation count, RSS observation,
MAT comparison, SSH, heap download or remote query/import was executed by this
agent. Removing the conversion path is structural evidence, not a measured
latency or memory claim. Root freezes a release candidate and performs the
independent same-snapshot complete-query A/B before reporting speed benefit.
