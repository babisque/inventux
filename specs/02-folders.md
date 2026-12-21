# Project Specification: Folder sizes

## 1. Overview and Goal
* **Purpose:** Show what occupies a partition, largest first.
* **Success criteria:** The user navigates in and out of folders, sees progress and can cancel a scan.

## 2. Tech Stack and Architecture
* **Scanning:** `std::fs` in parallel with rayon.
* **Mounts:** `/proc/self/mountinfo` to detect mount boundaries. Device numbers are not enough: btrfs subvolumes have their own without being mounts.
* **Partition with several mounts:** each mount point is listed first, and content visible through two mounts counts once.

## 3. Executable Commands
* **Dev:** `cargo run -p inventux`
* **Tests:** `cargo test -p inventux-core scan`
* **Lint:** `cargo clippy --workspace --all-targets -- -D warnings`
* **Format:** `cargo fmt --all --check`

## 4. Project Structure
* `crates/core/src/scan.rs`: walking and sizes.
* `crates/cli/src/tui/folders.rs`: screen.

## 5. Code Style and Conventions
* Size is allocated blocks, not apparent size; hard links count once, in the first folder by name.
* Files under 1 MiB are grouped as "N small files" in each folder.
* Snapshot folders are found by name on btrfs: `.snapshots` and `timeshift-btrfs`.
* `Esc` cancels a scan or goes back one level, and quits only from the disks screen.
* Tests use temp trees with symlinks, hard links, sparse files and unreadable folders.

## 6. Boundaries
* **Always:** Say that btrfs totals are approximate (compression, reflinks, snapshots) and report skipped snapshot folders.
* **Ask first:** Before adding an on-disk scan cache.
* **Never:** Follow symlinks or cross into another mount point.
