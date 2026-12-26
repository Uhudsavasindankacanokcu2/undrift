---
name: undrift
description: >
  Cross-verify README, AGENTS.md, SKILL.md, .env.example, workflows, and plugin
  manifests against live source code to catch broken paths, phantom scripts,
  ghost CLI flags, env parity gaps, and version drift in milliseconds.
---

# undrift

Keep repository docs, agent instructions, and configs synchronized with actual code.

## Usage

```sh
# Audit the current repository
undrift check --fail-on medium .

# Emit SARIF 2.1.0 for GitHub Code Scanning
undrift check --format sarif .

# Inspect extracted ground-truth CLI flags, scripts, env vars, and manifest versions
undrift facts .
```

If `undrift` is not on `PATH`, install with `brew install Uhudsavasindankacanokcu2/tap/undrift` or `cargo install --path .`.
