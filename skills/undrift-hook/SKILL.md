---
name: undrift-hook
description: >
  Run undrift as a deterministic Claude Code / Codex / Cursor Stop-hook
  hallucination blocker or git pre-commit drift gate, blocking unverified file
  paths, line numbers, CLI flags, env vars, and scripts in under 30 ms.
---

# undrift-hook

Wire `undrift` directly into your AI coding agent's `Stop` lifecycle hook or git `pre-commit` hook.

## Claude Code / Codex Stop Hook

Add to `.claude/settings.json` (or user settings):

```json
{
  "hooks": {
    "Stop": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "undrift hook stop",
            "timeout": 10
          }
        ]
      }
    ]
  }
}
```

When `stop_hook_active` is `false` and the assistant's reply cites a non-existent path, overflowed line number, ghost CLI flag, or missing script, `undrift hook stop` emits `{"decision":"block","reason":"..."}` so the agent fixes the claim before returning.

## Git Pre-Commit Gate

```sh
undrift hook pre-commit --dir .
```
