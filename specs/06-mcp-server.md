# Project Specification: MCP server

## 1. Overview and Goal
* **Purpose:** Let an AI assistant read inventux data through the Model Context Protocol, so it can analyze disk usage and suggest optimizations to the user.
* **Success criteria:** An MCP client (Claude Code, Claude Desktop) lists the tools, calls them and gets the same data as the TUI. The assistant can say what is using space and propose what the user could clean, without the server changing anything.

## 2. Tech Stack and Architecture
* **SDK:** rmcp 3.16 (official Rust SDK), features `server`, `macros`, `transport-io`.
* **Runtime and schemas:** tokio 1.55, schemars 1.2.
* **Transport:** stdio only. The AI client starts `inventux mcp` and stops it; no daemon, no network port.
* **Architecture:** tools are thin wrappers over `crates/core`. Same data, same JSON types as `--json`.
* **Tools (all read-only):**

| Tool | Input | Output |
|---|---|---|
| `list_disks` | none | Disks, partitions, size, used, free |
| `folder_sizes` | `path`, `depth` (max 3), `limit` (max 100) | Largest entries under `path` |
| `list_apps` | `sort` (size or name), `limit`, `include_all` | Installed apps with size and source |
| `find_leftovers` | `min_size` | Cache and possible leftovers with size, confidence and reason |
| `check_space` | `used_percent`, `min_free_bytes` | Filesystems over the threshold |

* **Prompt:** `suggest_cleanup` tells the assistant to call the tools, rank findings by size and confidence, and explain each suggestion. It never presents an item as safe to delete.

## 3. Executable Commands
* **Dev:** `cargo run -p inventux -- mcp`
* **Tests:** `cargo test --workspace mcp`
* **Lint:** `cargo clippy --workspace --all-targets -- -D warnings`
* **Format:** `cargo fmt --all --check`
* **Inspect:** `npx @modelcontextprotocol/inspector cargo run -p inventux -- mcp`
* **Register in Claude Code:** `claude mcp add inventux -- inventux mcp`

## 4. Project Structure
* `crates/cli/src/mcp/mod.rs`: server setup and the `mcp` subcommand.
* `crates/cli/src/mcp/tools.rs`: tool definitions and input types.
* `crates/cli/src/mcp/prompts.rs`: the `suggest_cleanup` prompt.
* `crates/cli/tests/mcp.rs`: calls each tool over an in-memory transport.

## 5. Code Style and Conventions
* Each tool input is a struct deriving `Deserialize` and `JsonSchema`, with a description on every field.
* Tool functions only call core and convert the result; no logic of their own.
* Every list tool has a default `limit` and a hard maximum.
* Tool errors are returned as MCP tool errors with a plain message, never a panic.
* Nothing is printed to stdout besides protocol messages; logs go to stderr.
* Comments and readability: follow `CLAUDE.md`.

## 6. Boundaries
* **Always:** Keep every tool read-only, cap output size, and return paths the process cannot read as "no access".
* **Ask first:** Before adding a tool, a resource, an HTTP transport, or any tool that takes a path outside mounted filesystems.
* **Never:** Add a tool that deletes, moves, edits or runs commands. Never return file contents, only names, sizes and dates. Never escalate privileges.
