# undrift truth gate

Before committing documentation, agent skill edits, CLI flag changes, or PR summaries, verify them against live repository code:

1. Run `undrift check --fail-on medium .` (or MCP tool `undrift_check`) to catch dead file links, line-range overflows, phantom `npm run`/`make`/`cargo --features` commands, undocumented `--flags`, `.env.example` drift, and plugin manifest version skew.
2. Pipe any agent handoff note or PR description through `undrift claim -` (or `undrift_claim`) to confirm every cited path, line number, flag, env var, script, and exported symbol actually exists on disk.
3. Never leave stale file paths or renamed flags behind in `README.md`, `AGENTS.md`, or `SKILL.md`.
