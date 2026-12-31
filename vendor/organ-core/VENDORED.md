# Vendored organ-core

- Source: `yuluo554-rewrite/organ-core-rs` (local Phase 0 workspace) commit `d0470be`
- Copied: 2026-12-31
- Files: `src/{lib,basis,cli,exit,io,json,ledger,num,registry}.rs` + `LICENSE`
- Modifications: `Cargo.toml` rewritten from workspace fields to explicit
  version/edition so this directory is a standalone path dependency; two
  clippy-only `.iter().any(|v| *v == verdict)` -> `.contains(&verdict)` rewrites
  in `src/ledger.rs` (behaviour identical).
- License: MIT (see `LICENSE`).
