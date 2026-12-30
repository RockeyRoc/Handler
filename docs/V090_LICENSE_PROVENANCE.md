# Handler v0.9.x License Provenance & Clean-Room Compliance Manifest

This document records the licensing provenance, authorship model, and Apache-2.0 compliance verification for Handler's core workspace crates introduced and refactored across the `v0.9.x` architecture series.

## License Basis

- **Repository License**: Apache License 2.0 ([LICENSE](../LICENSE))
- **Attribution & Notices**: [NOTICE](../NOTICE)
- **Workspace Cargo Inheritance**: Every workspace crate declares `license.workspace = true` in its `Cargo.toml`, inheriting `Apache-2.0` from the root `Cargo.toml`.

## Core Crate Provenance Matrix

| Crate | Path | License | Authorship & Provenance |
|---|---|---|---|
| `handler-policy` | `crates/handler-policy` | `Apache-2.0` (`license.workspace = true`) | Clean-room Rust implementation of command/path safety policies, NTFS ADS guards, topic-boundary enforcement, and multi-tier approval gating. |
| `handler-tools` | `crates/handler-tools` | `Apache-2.0` (`license.workspace = true`) | Clean-room Rust tool trait registry, schema validation, read-only concurrency metadata, and deterministic tool dispatch contracts. |
| `handler-exec` | `crates/handler-exec` | `Apache-2.0` (`license.workspace = true`) | Clean-room Rust sandboxed command execution, process group lifecycle management, bounded output capture, and WSL/local execution bridges. |
| `handler-protocol` | `crates/handler-protocol` | `Apache-2.0` (`license.workspace = true`) | Clean-room Rust JSON-RPC 2.0 control plane protocol types, streaming event frames, and client/server transport envelopes. |
| `handler-memory` | `crates/handler-memory` | `Apache-2.0` (`license.workspace = true`) | Clean-room Rust scoped memory persistence, three-tier context compaction (microcompact, structured summary, overflow recovery), crash journal, and state rewind primitives. |

## Clean-Room Verification Guarantees

1. **Zero Proprietary or Unlicensed Source Inclusion**: All Rust modules under `crates/` and TypeScript UI components under `apps/handler-desktop/src/` are original clean-room implementations authored for Handler under Apache-2.0.
2. **External Skill Pack Separation**: Optional third-party skill collections carrying non-Apache licenses (such as AGPL packs) are excluded from official Apache-2.0 release bundles (`scripts/install_local.ps1` and `.github/workflows/release.yml`).
3. **Automated CI Enforcement**: Verified continuously via `crates/handler-bench/tests/regression_t118_t120.rs` (`t119_license_provenance_manifest_exists_and_zero_unlicensed_sources_in_workspace`) and `scripts/hygiene_check.py`.
