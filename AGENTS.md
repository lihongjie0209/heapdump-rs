# Project coordination

- Preserve existing benchmark scripts/results. All Git branches are lowercase.
- Root agent owns docs/DEVELOPMENT_PLAN.md, docs/API.md, heap-model, root Cargo.toml, Cargo.lock, CI and integration approval.
- Engine agent owns crates/heap-parser and crates/heap-analyzer; HTTP must not be a dependency of either crate.
- API agent owns crates/heap-server and crates/heap-store; frontend foundation agent owns web infrastructure/shared components; frontend workbench agent owns web/src/features/analysis.
- Every business HTTP endpoint uses POST. Bodies are JSON except multipart file chunks. All responses, including extraction/404/405 errors, use code/message/data. Progress uses POST polling, not GET SSE.
- Read docs/API.md before implementing. Contract changes must be reported to root before editing shared files.
- Work in your assigned HERDR-created worktree. Commit only your owned files; do not merge other branches. Report progress, blockers and final commit/tests to parent; wait for follow-up after completion. Do not silently stop. Do not spawn further agents without coordinating with root (four-slot limit).
- Rust: typed Result errors, no production unwrap/expect, cargo fmt and clippy. Meaningful parser/graph tests and API integration tests are required.
- React uses TypeScript, shadcn components and semantic tokens. No production demo/fake data. All server access goes through shared POST client. Add tests for user workflows, errors and precision.
- references/ contains ignored upstream source checkouts for reading only; document URL, exact commit and license. Never vendor copied implementation without license review.
