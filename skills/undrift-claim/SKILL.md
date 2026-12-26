---
name: undrift-claim
description: >
  Deterministically verify every file path, line number, CLI flag, env var,
  build script, and exported symbol cited inside an AI agent's reply, handoff
  card, or PR description against the live workspace on disk.
---

# undrift-claim

Verify an agent response or PR description before trusting or posting it.

## Usage

```sh
# Pipe a draft reply or PR summary via stdin
cat pr_body.md | undrift claim - --dir .

# Machine-readable JSON verdict (exits 1 if any claim fails)
undrift claim reply.md --dir . --json
```

Any `[FAIL]` row indicates a path, line number, flag, env var, script, or exported symbol that does not match the live repository.
