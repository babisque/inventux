# Project Specification: Low space alert

## 1. Overview and Goal
* **Purpose:** Warn the user when space is running out, even with the app closed.
* **Success criteria:** A desktop notification appears once when a filesystem goes over 90% used or under 10 GiB free.

## 2. Tech Stack and Architecture
* **Check:** `inventux check`, with `--notify` using `notify-send`.
* **Schedule:** hourly systemd user timer, managed by `inventux alert enable|disable`.

## 3. Executable Commands
* **Dev:** `cargo run -p inventux`
* **Tests:** `cargo test --workspace alert`
* **Lint:** `cargo clippy --workspace --all-targets -- -D warnings`
* **Format:** `cargo fmt --all --check`
* **Check:** `cargo run -p inventux -- check`

## 4. Project Structure
* `crates/core/src/space.rs`: thresholds.
* `crates/cli/src/alert.rs`: notification and timer units.

## 5. Code Style and Conventions
* Exit codes: 0 fine, 1 low space, 2 error.
* Both thresholds are configurable by flags.

## 6. Boundaries
* **Always:** Explain what is missing without systemd or `notify-send`; `check` still works.
* **Ask first:** Before writing anything besides the two units in `~/.config/systemd/user/` and the state file in `$XDG_STATE_HOME/inventux/`.
* **Never:** Run a background daemon or enable the timer without the user asking.
