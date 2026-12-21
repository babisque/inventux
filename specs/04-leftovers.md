# Project Specification: Cache and leftovers

## 1. Overview and Goal
* **Purpose:** Report cache, temporary files and folders that may remain from removed apps. Read-only.
* **Success criteria:** Each item shows size, path, last modified date, confidence and the reason.

## 2. Tech Stack and Architecture
* **Cache:** `/var/cache/pacman/pkg`, system journal, `~/.cache`, `/tmp`.
* **Orphan packages:** `pacman -Qdtq`.
* **Leftover locations:** `~/.config`, `~/.local/share`, `~/.local/state`, `~/.cache`, `~/.var/app`.

## 3. Executable Commands
* **Dev:** `cargo run -p inventux`
* **Tests:** `cargo test -p inventux-core leftovers`
* **Lint:** `cargo clippy --workspace --all-targets -- -D warnings`
* **Format:** `cargo fmt --all --check`

## 4. Project Structure
* `crates/core/src/leftovers.rs`: rules and ignore list.
* `crates/cli/src/tui/leftovers.rs`: screen.

## 5. Code Style and Conventions
* **High:** `~/.var/app/<id>` whose Flatpak is not installed.
* **Medium:** name matches no installed package, `.desktop` entry or binary in `PATH`.
* **Unknown:** anything ambiguous.
* Tests use a fake home and package list and cover every level.

## 6. Boundaries
* **Always:** Ignore desktop, shell and system folders, and warn that AppImage, cargo and npm installs can cause false positives.
* **Ask first:** Before adding a rule with high confidence.
* **Never:** Call an item "safe to delete" or delete it.
