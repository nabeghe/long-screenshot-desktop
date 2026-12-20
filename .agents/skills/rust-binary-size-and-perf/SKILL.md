---
name: rust-binary-size-and-perf
description: Keep ScrollStitch release binaries compact (~3-5 MB) and frame processing under 5 ms.
---

# Binary Size & Performance Guidelines

## Cargo Profile

`Cargo.toml` configures `[profile.release]` with `opt-level = "z"`, `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, and `strip = true`.

## Dependency Hygiene

- Keep `eframe` and `egui` `default-features = false` (use `glow` instead of `wgpu`, avoid `accesskit` and `persistence`/`serde`).
- Prefer `windows-sys` and `x11rb` over heavy abstraction crates.
- Keep `pico-args` for CLI parsing instead of `clap`.

## Verification

```sh
cargo build --release
ls -lh target/release/longscreenshot*
cargo test --release
```
