# Complete 4096-byte payload proof: prepared, not executed

Wait for root's CPU window. No remote MAT/native/Java operation is launched by
payload_plan.py; only pure local query preparation and decoder self-tests exist.
This follow-up closes the basic pilot's documented full-content gap. It is not a
performance timing and does not add native array-expression support.

1. Preserve the frozen 50k source/native/MAT identities. Reuse the existing
   functional MAT indexes for this **reopen functional** check; do not call it a
   fresh import. Create a separate new payload-evidence directory and record
   every command, exit, timeout, output, hash and selected raw object address.
2. Use the source-checked MAT locator in payload_plan.py to find row42's distinctive
   `p000000000000002a` prefix. It returns H2 ValueVarchar, Java String and byte-array
   addresses plus String coder. The prefix is only a locator, never a full payload
   assertion. Require a bounded nonempty result and coder0; if several heap
   instances share the business value, verify all selected candidates or freeze
   a deterministic address and disclose the multiplicity.
3. Resolve the H2 value/String `value` references with native `fields`, using the
   same raw HPROF addresses, and verify coder0 and primitive byte-array length4096.
   Keep the old native source pathname absent, as in the basic gate. MAT still
   has its own source, as required by its architecture.
4. Generate one MAT query using `array_query(raw_array_address)`: 4096 projections
   `a[0] AS b0, ... a[4095] AS b4095 FROM OBJECTS 0xADDRESS a`. The local pinned MAT
   ArrayIndexExpression source explicitly dispatches IPrimitiveArray indexing to
   `getValueAt(index)`. OQLQueryImpl resolves FROM OBJECTS addresses to the object,
   so no custom OSGi plugin/bootstrap is required by this approach. Actual query
   execution/rendering remains to be verified in the window; source feasibility
   is not a completed functional result.
5. The conservative single-argv guard includes the `-command=oql "..."` wrapper
   and rejects >=120000 bytes. A 4096-column query is below Linux's usual 128-KiB
   single-argument bound. Enforce exactly one MAT data row, header aliases b0..b4095
   in order and no truncation. If TXT rendering wraps/drops columns, fail and
   explicitly use a lossless CSV/API representation; do not parse a preview.
6. Native CLI `array --id ADDRESS --start START --limit COUNT` reads five pages:
   starts0/1000/2000/3000/4000, final count96. Use no unsupported native OQL array
   syntax. Require total4096 on every page and contiguous indices0..4095.
   payload_plan.native_bytes checks exact type/range/index coverage.
7. Normalize signed byte values to raw bytes with `value & 255`, then SHA all4096
   bytes. Require MAT/native full hashes equal, plus equality to the frozen
   generator's actual `H2LargeLoad.payload(42)` method. Prepared H2PayloadOracle.java
   invokes that method reflectively without invoking generator main/load or
   opening a database; compile/run it only under the window with generator classes
   on its classpath and a small heap. It does not create another heap workload.
   A second pure Python implementation provides an additional cross-check.
8. Record first/middle/tail byte windows and all full-content hashes. Any null,
   unsupported layout, missing page, wrong count, budget failure or byte mismatch
   is a failure/gap, not normalization permission. ASCII/coder0 is deliberately
   scoped; other JVM encodings require a separately validated decoding contract.

Current local helper self-test checks deterministic ASCII payload generation,
4096-byte extent, 5-page construction, signed-byte normalization and argument-size
bounds. It does not prove the MAT query, native content or Java oracle has run.
All actual full-content checks remain pending until root authorizes execution.
