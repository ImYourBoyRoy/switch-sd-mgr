@AGENTS.md

## Claude Code notes

- Use the update-plan list for multi-step work and keep to one subagent at a time (the laptop has 16 GB of RAM).
- Preview the GUI with the `gui-dev` launch config (`.claude/launch.json`; mock data unless the Tauri runtime is present).
- Project memory lives outside the repository (`~/.claude/projects/.../memory`); the git-ignored `MEMORY.md` is not committed.
