<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="assets/logo-light.svg">
  <img alt="undrift" src="assets/logo-light.svg" width="460">
</picture>

Deterministic cross-artifact truth verifier for documentation, AI agent skills, manifests, and agent completion claims. Single zero-dependency Rust binary with SARIF 2.1.0 output and a built-in stdio MCP server.

[![CI](https://github.com/Uhudsavasindankacanokcu2/undrift/actions/workflows/ci.yml/badge.svg)](https://github.com/Uhudsavasindankacanokcu2/undrift/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Uhudsavasindankacanokcu2/undrift?style=flat)](https://github.com/Uhudsavasindankacanokcu2/undrift/releases)
[![Downloads](https://img.shields.io/github/downloads/Uhudsavasindankacanokcu2/undrift/total?style=flat)](https://github.com/Uhudsavasindankacanokcu2/undrift/releases)
[![Rust](https://img.shields.io/badge/rust-std%20only-DEA584?logo=rust&logoColor=white)](Cargo.toml)
[![License](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

[Benchmarks](benchmarks/RESULTS.md) · [Security advisories](https://github.com/Uhudsavasindankacanokcu2/undrift/security/advisories/new) · [Contributing](CONTRIBUTING.md) · [Changelog](CHANGELOG.md) · [Sponsor](https://github.com/sponsors/Uhudsavasindankacanokcu2)

<p align="center">
  <img src="assets/terminal.svg" alt="Verbatim undrift check, claim, and test output" width="880">
</p>

## Why undrift exists

Markdown linters check formatting. Compilers check source files. Neither checks the seam where repositories and AI coding agents silently break:

- A developer or agent renames a file, removes a CLI flag, adds an environment variable, or bumps `Cargo.toml` — leaving `README.md`, `AGENTS.md`, `SKILL.md`, `.env.example`, and plugin manifests feeding stale instructions into every future session.
- An AI agent replies *"Updated `example/auth.rs:142`, added `--strict-mode`, wired `SESSION_SALT`, run `make test-e2e`"* when two of those claims do not exist on disk.

`undrift` builds ground-truth repository facts from your live source tree and verifies both repository docs (`undrift check`) and agent replies or PR summaries (`undrift claim`) deterministically in tens of milliseconds with zero external crates:

1. **`DRIFT-PATH`:** catches broken relative Markdown links, non-existent repo paths, and `#L10-L99` / `:120` line-anchor overflows, suggesting the closest renamed file via Levenshtein distance.
2. **`DRIFT-CMD`:** validates `npm run`, `pnpm run`, `yarn run`, `make`, and `cargo --features` commands in docs, skills, and GitHub Actions workflows against `package.json`, `Makefile`, and `Cargo.toml`.
3. **`DRIFT-FLAG`:** extracts defined `--flags` from Go, Rust, Python, and JS/TS source code and flags documented CLI invocations passing unknown flags.
4. **`DRIFT-ENV`:** cross-checks environment variables read in production code against `.env.example` and Dockerfiles to catch undocumented required vars and dead keys.
5. **`DRIFT-VERSION`:** detects version skew across `Cargo.toml`, `package.json`, `plugin.json`, `.claude-plugin/plugin.json`, `.codex-plugin/plugin.json`, `gemini-extension.json`, and `plugin.yaml`.
6. **`DRIFT-SKILL`:** checks `SKILL.md` YAML frontmatter completeness (`name`, `description`).
7. **`DRIFT-ROUTE`:** extracts registered HTTP handlers across Go, Rust, JS/TS, and Python and cross-checks `openapi.yaml`/`openapi.json` and documented HTTP endpoints.
8. **`DRIFT-SQL`:** replays `CREATE TABLE`, `ALTER TABLE` (`ADD`/`DROP`/`RENAME COLUMN`), and `DROP TABLE` across SQL migration files to flag stale documented `table.column` references.
9. **`.undrift.toml` config:** optional root config supporting `ignore_paths`, `disable_rules`, and `[severity]` rule overrides.
10. **`--fix-lines` & `--format github`:** repairs shifted `#Lstart-Lend` symbol anchors in place (`--dry-run` preview) and emits native GitHub Actions `::error`/`::warning` PR annotations.
11. **`undrift claim` & `undrift hook stop`:** verifies AI agent replies and PR bodies against live disk state, or blocks hallucinated references automatically in Claude Code / Codex / Cursor `Stop` hooks with loop protection (`stop_hook_active`).

<p align="center">
  <img src="assets/console.svg" alt="undrift verification surface and rules overview" width="880">
</p>

## Measured dogfooding results (10 real repos)

Full breakdown in [benchmarks/RESULTS.md](benchmarks/RESULTS.md):

| Repo | Stack | Files | Flags | Symbols | Findings | Latency |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| `unpipe` | Go | 33 | 12 | 33 | 0 | 28.2 ms |
| `undrift` | Rust | 35 | 11 | 33 | 0 | 28.4 ms |
| `unphone` | Go | 43 | 27 | 74 | 0 | 35.7 ms |
| `briefmap` | Go | 42 | 14 | 50 | 0 | 37.6 ms |
| `airghost` | Go | 53 | 17 | 80 | 0 | 38.7 ms |
| `reproof` | Rust | 39 | 9 | 50 | 0 | 49.7 ms |
| `unhack` | Go | 52 | 23 | 52 | 0 | 52.7 ms |
| `unleak` | Go | 69 | 35 | 142 | 0 | 62.0 ms |
| `ponytail` | JS / MD | 233 | 40 | 140 | 12 | 204.6 ms |

## Install

### CLI binary

```sh
brew install Uhudsavasindankacanokcu2/tap/undrift
```

```sh
curl -fsSL https://raw.githubusercontent.com/Uhudsavasindankacanokcu2/undrift/main/scripts/install.sh | sh
```

```sh
cargo install --git https://github.com/Uhudsavasindankacanokcu2/undrift
```

### AI agent plugins & skills

- **Antigravity CLI:** `agy plugin install https://github.com/Uhudsavasindankacanokcu2/undrift`
- **Claude Code:** `/plugin marketplace add Uhudsavasindankacanokcu2/undrift` then `/plugin install undrift@undrift`
- **Codex:** `codex plugin marketplace add Uhudsavasindankacanokcu2/undrift && codex plugin add undrift@undrift`
- **Gemini CLI:** `gemini extensions install https://github.com/Uhudsavasindankacanokcu2/undrift`
- **Cursor / Generic agents:** copy `.cursor/rules/undrift.mdc` or `rules/AGENTS.md` and `skills/undrift*/SKILL.md`
- **MCP clients:**
  ```json
  {
    "mcpServers": {
      "undrift": {
        "command": "undrift",
        "args": ["mcp", "--dir", "."]
      }
    }
  }
  ```

## Quick usage

```sh
# 1. Audit docs, agent skills, routes, .env.example, and manifests against source code
undrift check --fail-on medium .

# 2. Preview or repair shifted #Lstart-Lend documentation anchors automatically
undrift check --fix-lines --dry-run .

# 3. Emit GitHub Actions annotations or SARIF 2.1.0 for Code Scanning
undrift check --format github --fail-on medium .
undrift check --format sarif .

# 4. Verify an AI agent's reply or PR summary against the live workspace
cat pr_body.md | undrift claim - --dir .

# 5. Run as a Claude Code / Codex Stop-hook hallucination blocker or pre-commit gate
undrift hook stop --dir .
undrift hook pre-commit --dir .

# 6. Inspect ground-truth repository facts as JSON
undrift facts .

# 7. Offline self-verification suite (13 checks)
undrift test
```

### GitHub Action

```yaml
- uses: Uhudsavasindankacanokcu2/undrift@v1.1.0
  with:
    fail-on: medium
    check-pr-body: "true"
```
