# GhostLoom

GhostLoom is a from-scratch Rust bootloader / ghost-layer system: it boots a
device's stock OS untouched by default (fail-open), and on an explicit key
press hands control to a configurable "ghost" environment — checkpoints,
branches, COW storage views, debug-link and conformance tooling.

- Language of the authoritative docs: Arabic (`docs/docs/`).
- This site is the English companion (P5-02); it mirrors the Arabic docs —
  when in doubt, the Arabic spec + ADRs win (source precedence in
  `agent-docs/docs/AGENTS.md`).
