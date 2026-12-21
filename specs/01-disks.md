# Project Specification: Disks and partitions

## 1. Overview and Goal
* **Purpose:** Show each physical disk with its partitions, size and usage.
* **Success criteria:** Disks such as `sda` and `nvme0n1` appear separately, and mounted filesystem totals match `df`.

## 2. Tech Stack and Architecture
* **Disks:** `lsblk --json --bytes -o NAME,PATH,TYPE,SIZE,FSTYPE,LABEL,MODEL,MOUNTPOINTS`, parsed with serde_json.
* **Usage:** `statvfs` through rustix.

## 3. Executable Commands
* **Dev:** `cargo run -p inventux`
* **Tests:** `cargo test -p inventux-core disks`
* **Lint:** `cargo clippy --workspace --all-targets -- -D warnings`
* **Format:** `cargo fmt --all --check`

## 4. Project Structure
* `crates/core/src/disks.rs`: parsing and usage.
* `crates/cli/src/tui/disks.rs`: screen.

## 5. Code Style and Conventions
* Parsing takes a string, so tests run on `lsblk` JSON fixtures.
* Unknown usage is `Option::None`, never zero.

## 6. Boundaries
* **Always:** Include LUKS and LVM children, and count a filesystem mounted more than once (btrfs subvolumes) only once.
* **Ask first:** Before showing `loop`, `ram` or `zram` devices, which are hidden.
* **Never:** Mount or unmount anything. Unmounted partitions show size with usage "unknown".
