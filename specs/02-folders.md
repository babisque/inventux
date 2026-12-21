# Project Specification: Folder sizes

## 1. Overview and Goal
* **Purpose:** Show what occupies a partition, largest first.
* **Success criteria:** The user navigates in and out of folders, sees progress and can cancel a scan.

## 2. Tech Stack and Architecture
* **Scanning:** `std::fs` in parallel with rayon.
* **Mounts:** `/proc/self/mountinfo` to detect mount boundaries.

## 3. Executable Commands
* **Dev:** `cargo run -p inventux`
* **Tests:** `cargo test -p inventux-core scan`
* **Lint:** `cargo clippy --workspace --all-targets -- -D warnings`
* **Format:** `cargo fmt --all --check`

## 4. Project Structure
* `crates/core/src/scan.rs`: walking and sizes.
* `crates/cli/src/tui/folders.rs`: screen.

## 5. Code Style and Conventions
* Size is allocated blocks, not apparent size; hard links count once.
* Tests use temp trees with symlinks, hard links, sparse files and unreadable folders.

## 6. Boundaries
* **Always:** Say that btrfs totals are approximate (compression, reflinks, snapshots) and report skipped snapshot folders.
* **Ask first:** Before adding an on-disk scan cache.
* **Never:** Follow symlinks or cross into another mount point.
