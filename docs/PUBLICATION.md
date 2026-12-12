# Public source and profiling evidence

The public Git history excludes raw Linux perf.data captures. DWARF sampling may
copy process stack memory, including fragments of input buffers and environment
values. These binary captures are retained in the original local evidence archive;
they are not public release assets. Derived flamegraphs, folded symbolic stacks,
measurement JSON, source code and performance reports remain public.

Historical performance reports retain original source/binary SHA identifiers.
Public Git history is filtered only to remove raw memory captures. The accompanying
PUBLIC_HISTORY_MAP.txt maps original source commits to their public equivalents;
removed captures' original fingerprints stay in evidence manifests. A manifest may
therefore list a capture that is intentionally absent from public source. Do not
interpret that absence as a failed checksum or a replacement measurement.

GitHub Releases are built by .github/workflows/release.yml from v-prefixed version
tags. Quality checks must pass, then all four archives are built and smoke-tested.
The workflow uploads a draft, downloads every asset to verify SHA-256, and only
then publishes it. Re-running a completed release verifies published assets rather
than silently replacing them.
