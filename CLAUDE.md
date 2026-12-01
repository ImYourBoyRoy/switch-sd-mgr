@AGENTS.md

## Claude Code notes

Follow AGENTS.md for Remote_Build cache reuse and cleanup; generic-make ci does
not collect release packages, and local FullClean is not routine cache
maintenance.

- Use the update-plan list for multi-step work and keep to one subagent at a time (the laptop has 16 GB of RAM).
- Preview the GUI with the `gui-dev` launch config (`.claude/launch.json`; mock data unless the Tauri runtime is present).
- Project memory lives outside the repository (`~/.claude/projects/.../memory`); the git-ignored `MEMORY.md` is not committed.
