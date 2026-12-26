# Empirical Benchmark & Dogfooding Results

Measured with `undrift v1.0.0` (`cargo build --release`, empty `[dependencies]` in `Cargo.toml`) on Apple Silicon (macOS arm64).

## Real-Repository Precision & Latency (10 Repositories)

Each repository was audited end-to-end (`walk` + `extract_facts` + all 6 drift rules via `undrift bench <repo>`):

| Repository | Stack | Files Indexed | CLI Flags Extracted | Exported Symbols | Findings | Latency |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| `unpipe` | Go | 33 | 12 | 33 | 0 | 28.16 ms |
| `undrift` | Rust | 35 | 11 | 33 | 0 | 28.40 ms |
| `unphone` | Go | 43 | 27 | 74 | 0 | 35.69 ms |
| `briefmap` | Go | 42 | 14 | 50 | 0 | 37.55 ms |
| `airghost` | Go | 53 | 17 | 80 | 0 | 38.70 ms |
| `reproof` | Rust | 39 | 9 | 50 | 0 | 49.70 ms |
| `unhack` | Go | 52 | 23 | 52 | 0 | 52.72 ms |
| `unleak` | Go | 69 | 35 | 142 | 0 | 62.04 ms |
| `unskill` | Go | 39 | 14 | 44 | 1 | 22.53 ms |
| `ponytail` | JS / Markdown | 233 | 40 | 140 | 12 | 204.56 ms |

## Offline Detection Suite (`undrift test`)

`undrift test` creates a synthetic polyglot workspace containing all 6 drift classes (`DRIFT-PATH`, `DRIFT-CMD`, `DRIFT-FLAG`, `DRIFT-ENV`, `DRIFT-VERSION`, `DRIFT-SKILL`), verifies truthful vs hallucinated AI agent replies (`undrift claim`), validates SARIF 2.1.0 output, and executes a live stdio JSON-RPC 2.0 MCP round-trip (`10/10 PASS`).

## Reproducing Locally

```sh
undrift test
undrift bench .
undrift check --fail-on medium .
```
