# GhostLoom

From-scratch, open-source bootloader (**Rust + AArch64 assembly + build-generated binary artifacts**) whose primary target is **Android phones with an owner-unlocked bootloader**. It is a **base** developers customize for their devices via a declarative **Device Profile** plus a small **Board Package**: experimental kernels boot on real hardware with no runtime writes to storage and no reconfiguration of shared hardware, and without the key press the original Android boots transparently (fail-open).

**Status: phase 0 (foundations) — workspace scaffold.** The official design package lives in `docs/` (Arabic, fixed English terms; specs in `docs/docs/`, ADRs in `docs/adr/`). Planning docs and agent instructions live in `agent-docs/` (local-only, gitignored — not pushed). Execution status: `agent-docs/plans/STATUS.md`.

## Building

Prereq: rustup (the toolchain is pinned in [`rust-toolchain.toml`](rust-toolchain.toml): stable `1.99.1` + target `aarch64-unknown-none`).

```sh
cargo xtask          # list build subcommands (each lands with its phase-0 task)
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

CI (`.github/workflows/ci.yml`) mirrors the same checks: lint + unit (docs/docs/13-repo-layout.md §9). The custom `check-*` scripts land in P0-11.

## License

Code: **Apache-2.0 OR MIT** ([LICENSE-APACHE](LICENSE-APACHE), [LICENSE-MIT](LICENSE-MIT)) — ADR-0006. Docs: CC-BY-4.0. Clean-room: no GPL code, no OEM blobs; every binary artifact is built reproducibly from source in this repo.
