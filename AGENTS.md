# Project coordination — CLI V1

- Preserve existing benchmark scripts/results and stopped Web worktrees. Git branches are lowercase.
- Current authority: docs/DEVELOPMENT_PLAN.md and docs/CLI.md. User reauthorized implementation on 2026-12-12. V1 is CLI only, per-dump self-contained DuckDB, local catalog, single binary with no Java/Python/Node/DuckDB shared-library runtime requirement. Web/HTTP/frontend work stays paused.
- Root owns heap-cli, heap-model, root Cargo.toml/Cargo.lock, docs/DEVELOPMENT_PLAN.md, docs/CLI.md, CI, integration and approvals.
- Parser agent owns heap-parser, tools/parser, docs/PARSER_SUPPORT.md and docs/REFERENCES.md. Analyzer agent owns heap-analyzer, tools/analyzer and docs/ANALYZER.md. Store agent owns heap-store, tools/store and docs/STORAGE.md.
- Query agent owns heap-query language frontends and docs/QUERY.md; root owns its shared ir.rs contract. Store owns IR physical compilation, never raw language parsing.
- Work only in assigned HERDR worktree; commit owned files, report progress/blockers/final SHA and tests to parent, then wait. Do not merge other branches or spawn further agents without root coordination. User authorizes additional HERDR-managed agents beyond built-in collaboration slots; root schedules memory/CPU-heavy builds.
- Shared boundary changes go to root before editing. Parser/analyzer cannot depend on CLI/HTTP. Store must preserve query data so source removal doesn't break supported queries; database is canonical, catalog is discovery only.
- Rust: typed Result, no production unwrap/expect, fmt/clippy. Meaningful parser/graph/store/CLI tests required. Performance superiority to MAT needs comparable real-dump release measurements; never infer it from Rust or synthetic benchmarks.
- references/ contains ignored upstream checkouts. Record URL/SHA/license; do not copy Java GPL/EPL code into implementation. Java is permitted for development tests only.
- Future HTTP rules preserved: all business endpoints POST; JSON except multipart chunks; all responses code/message/data. They do not apply as a requirement to implement HTTP in V1.
