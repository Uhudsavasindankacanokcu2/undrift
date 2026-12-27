# Changelog

## v1.2.0 - 2026-12-27

- Added `DRIFT-SQL` rule parsing `CREATE TABLE`, `ALTER TABLE ... ADD/DROP/RENAME COLUMN`, and `DROP TABLE` across `migrations/*.sql`, `db/*.sql`, `sql/*.sql`, and `schema.sql` to catch stale documented `table.column` references (`Closes #3`).
- Added optional root `.undrift.toml` configuration (`src/config.rs`) supporting `ignore_paths`, `disable_rules`, and `[severity]` rule overrides with zero external crates (`Closes #4`).
- Expanded built-in `undrift test` suite from 13 to 15 checks.

## v1.1.0 — 2026-12-26

- Added `DRIFT-ROUTE` cross-checking OpenAPI (`openapi.yaml`/`openapi.json`) and documented HTTP endpoints against Go, Rust, JS/TS, and Python route registrations.
- Added `undrift check --fix-lines [--dry-run]` to repair shifted symbol `#Lstart-Lend` anchors and out-of-range line citations automatically.
- Added `undrift hook stop` (deterministic Claude Code / Codex / Cursor Stop-hook hallucination blocker with `stop_hook_active` loop guard) and `undrift hook pre-commit`.
- Added `--format github` workflow annotations, negative-existence prose guard, composite GitHub Action (`action.yml`), `.pre-commit-hooks.yaml`, and `Dockerfile`.

## v1.0.0 — 2026-12-26

- Initial release of `undrift` as a single zero-dependency Rust binary.
- Six deterministic cross-artifact drift rules: `DRIFT-PATH`, `DRIFT-CMD`, `DRIFT-FLAG`, `DRIFT-ENV`, `DRIFT-VERSION`, and `DRIFT-SKILL`.
- `undrift claim` agent-reply and PR-summary verifier checking cited paths, line numbers, CLI flags, env vars, scripts, and exported symbols against live disk state.
- Built-in SARIF 2.1.0 output, JSON output, stdio JSON-RPC 2.0 MCP server (`undrift mcp`), and multi-agent plugin manifests for Antigravity CLI, Claude Code, Codex, Gemini CLI, Hermes, and Cursor.
