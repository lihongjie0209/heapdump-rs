# Bounded parallel import decoding

The embedded-source API `scan_native_window_with_control(path, offset, length,
workers, cancelled)` scans only the fixed raw HPROF segment. Its positions, errors,
and object facts are relative to HPROF offset zero. Scan, symbol resolution, and
future worker readers independently open the path, never clone a shared OS cursor.
The caller must keep the private source path and raw segment immutable throughout
scanning. Native dangling-target diagnostics remain deferred to the index writer.

Stage A implements the bounded window with one worker. Other worker counts fail
explicitly; existing file APIs and non-`Sync` cancellation callbacks remain serial.

Stage B will parallelize instance payload validation/reference decoding only after
serial framing and class/inheritance layouts are complete. Jobs use existing object
record boundaries, not arbitrary byte ranges. Ordered bounded results must preserve
serial edge ordering and earliest-error selection. No throughput improvement is
claimed until comparable release measurements exist.
