# H2 50k: independent basic functional gate

**PASS for the explicitly tested basic scope.** No product code was changed.
CPU was released immediately after exact comparisons. This is one functional
pilot; recorded command/resource times are diagnostic, not performance samples
supporting a ratio, confidence interval or 10 GB scaling estimate.

- Host: SSH alias `home-ubuntu`, hostname DESKTOP-BMFJLPF, Linux/WSL.
- Remote evidence: `/root/heapdump-rs-validation/20261212/h2-validation/pilot-50000-store-03`.
- HPROF: 242407538 bytes, SHA-256 `a7be7684844866b2c4265163ef1b2d0200280bc7c5a3dbb9852e7ced86c2245b`.
- Native: `/root/heapdump-rs-validation/20261212/bin/heapdump-fe26294`, SHA-256
  `5b1d2d2905f1e38cdcd46e28bda90f6a35fa77672478c20eed1d05cb6468da7a`.
- MAT: root's pinned 1.17.0.20260601 distribution, archive SHA-256
  `e1ea80a7984d411e4c4d7dfbab092da9255f7b772d681a256a61049bcc883767`;
  API plugin `org.eclipse.mat.api_1.17.0.202606011933.jar`. The root had verified
  archive identity before this gate; this gate did not download/rebuild MAT.
- H2: 2.3.232, jar SHA-256
  `8dae62d22db8982c3dcb3826edb9c727c5d302063a67eef7d63d82de401f07d3`.
- Generator SHA-256 `dc88cf43a7b55ca4555a39212f957128e8a02e6f8a9a293519f50bc0613b1718`.
- Capture/JDK flags, live=true, committed table, secondary index and SQL oracle
  are preserved in capture.json. No synthetic Node roots or row arrays were added.

Preflight required >=16 GiB available RAM and >=30 GiB free disk, and passed.
All engine children were pinned to allowed CPUs 0,1 and had a 300-second timeout.
MAT used a private new source/index/workspace, keep-unreachable and Xmx4g. Native
used a fresh self-contained output/catalog. Both read precisely the same source
SHA. Source hard links avoid multiplying input bytes; engine indexes were fresh.

| Check | Exact result |
| --- | --- |
| JDBC business oracle | 50000 rows; 782 NULL payload rows; 201596928 payload characters; AMOUNT exact sum 1249974998 and signed-long extrema |
| Ordinary H2 histogram | All 136 non-array `org.h2.*` classes match; no duplicate class-name/loader ambiguity in the observed maps |
| Genuine ValueBigint field predicate | Four `(raw address, value)` rows for CREATED_MILLIS range [1700000025000,1700000025004), exact multiset match |
| Signed-long extrema | Three exact object/value rows: MAX once, MIN twice; multiplicity retained |
| Java reference-null predicate | All 50968 ValueVarchar `type=null` object addresses match, after 51 native CLI pages |
| Source-independent reopen | Private native source pathname moved; created-millis query result unchanged |

Selected class counts are **heap facts for this SHA only**: ValueBigint=100202,
ValueVarchar=100186, ValueNull=1, DefaultRow=50007. They are not the JDBC row count.
SQL NULL is a ValueNull singleton representation, whereas the nullable `type`
query tests actual zero Java reference fields. No address was converted through
MAT dense IDs or binary64. Native's complete numeric fields are validated by the
cross-tool projections, with original HPROF addresses and exact long values.

Canonical full-result digests (sorted exact integer tuples):

- Created range: `9abdce9bd683f8d22ecfc170070a515cca04f09bab2ec6962fade0897125bb60`.
- Extrema: `f1473a9be19cccc563f8eb4698c89082db57cecd4a718ed38a248970464d5964`.
- Java NULL addresses: `d9b27ff4dd4e8e36d3b4b277617868a9f9d7dac7e805a5e55e136fb266bc9ed3`.

These match MAT/native independently emitted outputs. Header/footer counts and
all native cursors were checked; truncated output is not treated as success.
The complete ordinary-class maps and diagnostic argv/times are committed.

## Explicit limits

Full 4096-character payload SHA, selected array pages/ref labels and matched
root-policy path/dominator results were **not tested** in this basic gate. Normal
MAT String toString resolves at a 1024-character preview limit; it is not a full
payload oracle. Full-content follow-up must use MAT primitive-array API/pages or
an explicit complete reader and compare native/source values, not normalize away
truncation. Native still has its documented estimated shallow-size model; MAT
keep-unreachable/root and weak-reference policies were not proved identical.
Cross-tool retained bytes, root paths and idom are therefore unverified or
incomparable here. No favorable numbers are substituted for those missing checks.

The 250k HPROF exists but this gate did not import/analyze it. Approximately-10GB
capture/import and repeated fresh MAT/native timing require separate approval
and resource/CPU windows. Basic functional pass supports proceeding to the next
controlled stage; it does not establish full feature or resource readiness.

## Preserved harness failures

No product correction was needed. All attempts are preserved remotely and small
failure records are committed:

1. `pilot-50000-store-01`: native fresh import returned exit 0 / `code:"OK"`.
   The initial runner incorrectly expected numeric code 0 and stopped. This was a
   harness-envelope mistake, not an engine failure.
2. `pilot-50000-store-02`: fresh native import passed. Histogram requested limit
   10000; the CLI correctly rejected it with exit 2 because the cap is 1000.
   Runner fixed the limit and implemented complete 1000-row query pagination.
3. `pilot-50000-store-03`: new fresh native/MAT run; all stated comparisons passed.

The failed attempts are not silently discarded or counted as product performance
samples. The successful run is not a three-repetition performance benchmark.
