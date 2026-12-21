# CLAUDE.md

Follow [AGENTS.md](./AGENTS.md) as the single source of truth for repository architecture, security boundaries, language contract, invariants (`scripts/check_invariants.py`), and git gates.

## Project Skills (`.claude/skills/`)

- `verify-ctdozlite` — End-to-end runtime verification of the compiled `ctdozlite` binary (`--data-dir`, authenticated `127.0.0.1` HTTP API, `autoreply_rules.json` persistence, MCP JSON-RPC).
- `verify-updater-formal` — Formal TLA+ / TLC verification of the portable self-update transaction in `src/updater.rs`.
