# inventux

Lightweight Linux tool that shows where disk space goes: disks, partitions, folders, apps and leftovers.
Terminal UI first, GUI later. Specs live in `specs/`; read the relevant one before implementing.

## Stack
- Rust (stable, edition 2024), Cargo workspace
- `crates/core`: data collection, no UI code
- `crates/cli`: `inventux` binary (TUI with Ratatui, `--json` output, `check` command, `mcp` read-only MCP server over stdio)

## Run commands
- dev: `cargo run -p inventux`
- test: `cargo test --workspace`
- lint: `cargo clippy --workspace --all-targets -- -D warnings`
- format: `cargo fmt --all`

## Conventions
- Code, docs, specs and UI strings in English.
- Prefer small functions and plain structs; no abstraction without a second use.
- Syntactic sugar is welcome when it makes code easier to read; never write code that is hard to read and interpret.
- One idea per line: no dense one-liners or nested closures; split long iterator chains.
- No comments, including doc comments, unless extremely necessary (something code cannot express and that would cause a bug if missed).
- Every new feature ships with tests.
- Support any distro: package managers are separate providers, and a missing one is never an error.
- Run without root. Report unreadable paths as "no access" instead of skipping them silently.
- No `Co-Authored-By` trailers in commits.

## Off-limits (never without explicit instruction)
- Code that deletes, moves or edits the user's files. The MVP is read-only (exception: `specs/05-low-space-alert.md`).
- `sudo` or any privilege escalation.
- Tests that touch the real system or `$HOME`; use fixtures and temp dirs.

## Fallbacks (when in doubt)
- Propose 2 options and ask me to pick.
- If unsure whether a folder is a leftover, mark it as unknown.
- Ask before adding a dependency or changing the JSON output format.
