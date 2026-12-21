# Project Specification: Installed apps

## 1. Overview and Goal
* **Purpose:** List installed apps and how much space each one takes.
* **Success criteria:** pacman and Flatpak apps appear with name, version, size and source, sortable by size or name.

## 2. Tech Stack and Architecture
* **pacman:** `LC_ALL=C pacman -Qi`.
* **Launchers:** `.desktop` files in `/usr/share/applications` without `NoDisplay=true` or `Hidden=true`, mapped to packages with `LC_ALL=C pacman -Qqo`.
* **Flatpak:** `LC_ALL=C flatpak list --app --columns=application,name,version,size,installation`. Runtimes are not listed.

## 3. Executable Commands
* **Dev:** `cargo run -p inventux`
* **Tests:** `cargo test -p inventux-core apps`
* **Lint:** `cargo clippy --workspace --all-targets -- -D warnings`
* **Format:** `cargo fmt --all --check`

## 4. Project Structure
* `crates/core/src/apps/`: `mod.rs` plus one file per provider.
* `crates/cli/src/tui/apps.rs`: screen.

## 5. Code Style and Conventions
* Each provider implements the same trait.
* Parsers take a string and are tested with fixtures.
* `a` opens the screen from the disks screen; `s` sorts by size or name and `p` toggles all packages.

## 6. Boundaries
* **Always:** Default to apps with a `.desktop` entry, with a toggle for all packages, and name any data that is missing.
* **Ask first:** Before adding a new provider.
* **Never:** Install, update or remove packages.
