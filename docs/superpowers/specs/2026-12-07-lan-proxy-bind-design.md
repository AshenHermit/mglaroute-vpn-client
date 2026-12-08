# LAN Accessible HTTP Proxy — Design

Status: accepted

## Context

Desktop xray connection inbound currently binds `127.0.0.1:<local_proxy_port>` (default `10808`). User needs same port reachable through all local addresses: `localhost`, `127.0.0.1`, LAN IP `192.168.0.100`. Binding address is fixed to all interfaces; no settings field or SQLite migration.

## Scope

Desktop connection core only (`ConnectionPlatform::Desktop`). Probe cores stay on `127.0.0.1` with ephemeral ports.

## Changes

- `apps/desktop/src-tauri/src/core/config.rs`: `mixed_inbound` takes explicit `listen`; desktop connection config uses `0.0.0.0`, probe config stays `127.0.0.1`.
- `apps/desktop/src-tauri/src/commands/mod.rs`: port-conflict test reserves `0.0.0.0`.
- `docs/e2e-checklist.md`, `AGENTS.md`: document LAN reachability and no-auth firewall requirement.

## Security

Inbound has `noauth: true`. Binding `0.0.0.0` exposes an open proxy to the LAN. Firewall must restrict access to trusted devices. No credentials/URLs in logs or sidecars.

## Verification

- `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1`
- Manual: after Connect, test proxy via `127.0.0.1:10808`, `localhost:10808`, `192.168.0.100:10808`, and from another trusted LAN device.
