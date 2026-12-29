# Handler v0.9.0 License & Provenance Manifest (T119)

> Audits all new and modified components introduced under `workflows/design-v0-9-0.md`.
> License boundary rule: **Zero** source files copied or mechanically translated from proprietary or unlicensed repositories (`anthropics/claude-code`, `anthropics/claude-agent-sdk-typescript`, `liuup/claude-code-analysis`).

## 1. Crate Provenance Table

| Crate / File | Origin | License | Direct Ported Files | Notes |
| --- | --- | --- | --- | --- |
| `crates/handler-core/src/skills.rs` | Original Handler implementation | Apache-2.0 | None | Exact `/slug` parsing, URL/path negative controls, progressive injection plan |
| `crates/handler-core/src/ctf_ledger.rs` | Original Handler implementation | Apache-2.0 | None | Full causal FlagSourceGuard provenance chain & JEV gating |
| `crates/handler-core/src/ctf_intake.rs` | Original Handler implementation | Apache-2.0 | None | Multi-signal CTF classification, SHA-256 attachment dedup, NTFS ADS/symlink guard |
| `crates/handler-core/src/doctor.rs` | Original Handler implementation | Apache-2.0 | None | Dry-run workspace normalization with manifest hashes and verified rollback |
| `crates/handler-brain/src/migration.rs` | Original Handler implementation | Apache-2.0 | None | Non-destructive memory inventory, idempotent migration, rollback, dual-read adapter |
| `crates/handler-policy/` | Original Handler implementation (behavioral reference: Codex Apache-2.0 `8eb11e410dab255ba2cb9ab4545b73e4805a3e1a` hooks/execpolicy & Claude CLI Hook JSON protocol) | Apache-2.0 | None | Independent Rust permission state machine, explicit `privilege_rank()`, immutable safety redlines, lifecycle hook dispatcher |
| `crates/handler-tools/` | Original Handler implementation | Apache-2.0 | None | `HandlerTool` contract, per-resource async RwLock dispatcher, attempt tracking, extension catalog |
| `crates/handler-exec/` | Original Handler implementation (architectural reference: Codex Apache-2.0 `8eb11e410dab255ba2cb9ab4545b73e4805a3e1a` orchestrator & sandboxing matrix) | Apache-2.0 | None | Versioned `ExecutionPlan`, real `bwrap` readiness probe & argv builder, honest `Unisolated` fallback reporting, controlled retry on `SandboxDenied` only |
| `crates/handler-protocol/` | Original Handler implementation (protocol shape reference: Codex Apache-2.0 `8eb11e410dab255ba2cb9ab4545b73e4805a3e1a` `app-server-protocol`) | Apache-2.0 | None | Authoritative Thread/Turn/Item/Approval/AsyncTask/Evidence schema, `thread/compact/start`, `expected_turn_id` steer, exclusive write leases |
| `crates/handler-memory/` | Original Handler implementation (two-phase lock concept reference: Codex Apache-2.0 `8eb11e410dab255ba2cb9ab4545b73e4805a3e1a` `memories/write`) | Apache-2.0 | None | Scoped TopicMemory/AgentMemory, `indexNotUpdated` fault handling & rebuild, external merge lock, `blobs/<sha256>` externalizer, compaction circuit breaker, tracked file rewind, 6-point crash journal |
| `crates/handler-swarm/src/v090_collab.rs` | Original Handler implementation | Apache-2.0 | None | L1/L2/L3 async lifecycle hub, fencing `TaskClaim`, bounded idempotent Mailbox, Lane isolation & audited merge |
| `crates/handler-server/src/lib.rs` | Original Handler implementation | Apache-2.0 | None | Unified single-core JSON-RPC 2.0 AppServer integrating `handler-protocol`, `handler-policy`, and `handler-exec` readiness |

## 2. Third-Party Attribution Check

- Root `LICENSE`: Apache License 2.0 (preserved).
- Root `NOTICE`: Preserved and verified; no third-party vendored source trees were copied into `crates/handler-*`.
- Unlicensed / proprietary reference repositories under `../参考/` remain strictly outside the `Handler/` git repository and are NOT linked or vendored into the Apache-2.0 workspace.
