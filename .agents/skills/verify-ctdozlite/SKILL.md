---
name: verify-ctdozlite
description: Drive the compiled `ctdozlite` (`zalo-rust`) desktop binary end to end through its isolated `--data-dir` CLI, authenticated `127.0.0.1` HTTP REST API (`--api-port --api-only`), auto-reply persistence, and MCP JSON-RPC endpoints. Use when verifying runtime startup, HTTP/MCP handlers, `--data-dir` isolation, or before accepting UI/CLI/API behavior changes in `ctdozlite`.
---

# Verify `ctdozlite` (`zalo-rust`)

Empirical runtime verification harness for `ctdozlite`. Launches the real binary with an isolated disposable `--data-dir` and an ephemeral `127.0.0.1` port, proves HTTP auth fail-closed behavior, health/status readiness, CLI isolation, `autoreply_rules.json` round-trip persistence, and MCP JSON-RPC `tools/list`, captures durable proof artifacts outside the data directory, and tears down only the spawned PID.

Canonical helper script & feature docs live in `.cursor/skills/verify-ctdozlite/` (single source of truth across Cursor, Antigravity, Codex, and Claude Code).

## Isolation

- Each verification run creates a fresh temporary `--data-dir` (or uses the caller's disposable `--data-dir`) and binds a distinct loopback port (`--api-port`).
- Never point `--data-dir` at a live user session directory or share a running instance's port.
- Always require an explicit `CTDOZLITE_API_TOKEN` for `--api-port --api-only`; the server refuses to start without it.

## Launch

Build the binary once if missing (reusing the repository toolchain requirements on Windows CMake 4.x):

```sh
CMAKE_POLICY_VERSION_MINIMUM=3.5 cargo build --locked --bin ctdozlite
```

Launch the helper (starts `ctdozlite --data-dir <tmp> --api-port <port> --api-only` with `CTDOZLITE_API_TOKEN` and waits until `GET /health` returns HTTP `200` with `"app": "ctdozlite"`):

```sh
python -B .cursor/skills/verify-ctdozlite/scripts/verify_ctdozlite.py launch --binary <path-to-ctdozlite> --evidence-dir <proof-dir>
```

## Doctor

Read-only check verifying PID liveness, unauthenticated `401` rejection, and authenticated `200` on `/health` and `/api/v1/status`:

```sh
python -B .cursor/skills/verify-ctdozlite/scripts/verify_ctdozlite.py doctor --evidence-dir <proof-dir>
```

## Drive

Maintained feature index and journeys:
- `.cursor/skills/verify-ctdozlite/features/README.md`
- `.cursor/skills/verify-ctdozlite/features/data-dir-and-cli.md`
- `.cursor/skills/verify-ctdozlite/features/local-http-api.md`
- `.cursor/skills/verify-ctdozlite/features/autoreply-rules.md`
- `.cursor/skills/verify-ctdozlite/features/mcp-jsonrpc.md`

Run the full automated drive + cleanup workflow:

```sh
python -B .cursor/skills/verify-ctdozlite/scripts/verify_ctdozlite.py all --binary <path-to-ctdozlite> --evidence-dir <proof-dir>
```

Individual subcommands (`drive-cli`, `drive-autoreply`, `drive-mcp`) also run against a launched instance via `--evidence-dir <proof-dir>`.

## Cleanup

Stops only the exact PID recorded in `<proof-dir>/instance.json` and removes only the disposable `--data-dir`, keeping all proof artifacts in `--evidence-dir`:

```sh
python -B .cursor/skills/verify-ctdozlite/scripts/verify_ctdozlite.py cleanup --evidence-dir <proof-dir>
```
