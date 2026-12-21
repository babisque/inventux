# Project Specification: inventux

## 1. Overview and Goal
* **Purpose:** A lightweight Linux terminal app that helps an average user understand what is using disk space and why.
* **Success criteria:** On any distro, the user sees disks, the largest folders, installed apps and possible leftovers without root, and gets a low space alert.

## 2. Tech Stack and Architecture
* **Language:** Rust 1.97, edition 2024, Cargo workspace.
* **TUI:** Ratatui 0.30, Crossterm 0.29.
* **CLI and data:** clap 4.6, serde 1, serde_json 1.
* **System and scanning:** rustix 1.1 (`statvfs`), rayon 1.12.
* **Errors and tests:** thiserror 2 in core, anyhow 1 in the binary, tempfile 3.
* **MCP:** rmcp 3.16, tokio 1.55, schemars 1.2, see [06](06-mcp-server.md).
* **Architecture:** `core` collects data, `cli` presents it. Single binary, no daemon.
* **Order:** [01](01-disks.md), [02](02-folders.md), [03](03-apps.md), [04](04-leftovers.md), [05](05-low-space-alert.md), [06](06-mcp-server.md).

## 3. Executable Commands
* **Dev:** `cargo run -p inventux`
* **Tests:** `cargo test --workspace`
* **Lint:** `cargo clippy --workspace --all-targets -- -D warnings`
* **Format:** `cargo fmt --all --check`
* **Release:** `cargo build --release -p inventux`

## 4. Project Structure
* `crates/core/src/`: data collection, one module per feature.
* `crates/cli/src/`: argument parsing, `--json` output and TUI screens in `tui/`.
* `crates/core/tests/fixtures/`: captured command outputs.
* `specs/`: these files.

## 5. Code Style and Conventions
* Small functions, plain structs, no `unwrap` outside tests.
* Sizes are `u64` bytes; format them only in the UI.
* Comments and readability: follow `CLAUDE.md`.
* Example:

```rust
pub fn used_percent(used: u64, available: u64) -> Option<u64> {
    let usable = used.checked_add(available)?;
    if usable == 0 {
        return None;
    }
    let scaled = used.checked_mul(100)?;
    Some(scaled.div_ceil(usable))
}
```

## 6. Boundaries
* **Always:** Run without root, show unreadable paths as "no access", keep the UI responsive and scans cancellable.
* **Ask first:** Before adding a dependency or changing the JSON output format.
* **Never:** Delete, move or edit user files, or escalate privileges. Out of the MVP: cleanup, SMART, GUI, apt/dnf/Snap, translations.
