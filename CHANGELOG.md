# Changelog

## v1.0.0 — 2026-12-26

- Initial release of `undrift` as a single zero-dependency Rust binary.
- Six deterministic cross-artifact drift rules: `DRIFT-PATH`, `DRIFT-CMD`, `DRIFT-FLAG`, `DRIFT-ENV`, `DRIFT-VERSION`, and `DRIFT-SKILL`.
- `undrift claim` agent-reply and PR-summary verifier checking cited paths, line numbers, CLI flags, env vars, scripts, and exported symbols against live disk state.
- Built-in SARIF 2.1.0 output, JSON output, stdio JSON-RPC 2.0 MCP server (`undrift mcp`), and multi-agent plugin manifests for Antigravity CLI, Claude Code, Codex, Gemini CLI, Hermes, and Cursor.
