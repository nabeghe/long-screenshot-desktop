---
name: stitcher-regression-testing
description: Record live capture sessions with --record and verify deterministic stitcher regressions using replay and synthetic tests.
---

# Stitcher Regression Testing

Use this workflow when investigating an alignment issue or adding regression coverage to `src/stitcher.rs`.

## 1. Capture a Problematic Session

```sh
cargo run --release -- --debug --record path/to/session_dir
```

This writes deduplicated PNG frames and `frames.txt` into `path/to/session_dir`.

## 2. Replay Offline

```sh
cargo run --release -- replay path/to/session_dir --tolerance 20.0
```

Inspect `path/to/session_dir/stitched.png` to verify alignment, sticky bar isolation, and side-panel cropping.

## 3. Add a Deterministic Test

Add a synthetic test case to `tests/stitcher_scenarios.rs` or `tests/stitcher_metadata.rs` reproducing the scroll pattern, then run:

```sh
cargo test --workspace
```
