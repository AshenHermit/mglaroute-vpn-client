# Service body deep probe — implementation plan

## File structure

- `apps/desktop/src-tauri/src/probe/service_check.rs`: change service check to
  read up to configured bytes from each 2xx response body within one timeout;
  add unit tests with mock proxy.
- `apps/desktop/src-tauri/src/probe/cycle.rs`: pass configured body bytes from
  settings into `check_service_profile`.
- `apps/desktop/src-tauri/src/storage/models.rs`: add
  `service_probe_body_bytes: i64` with default `32768`.
- `apps/desktop/src-tauri/src/storage/schema.sql`: bump to `user_version = 5`
  and add column default `32768` to the fresh schema.
- `apps/desktop/src-tauri/src/storage/mod.rs`: add v4 -> v5 migration for
  existing databases.
- `apps/desktop/src-tauri/src/storage/repos.rs`: read/insert/update the new
  column, clamp on read to `0..=1048576`.
- `apps/desktop/src-tauri/src/commands/settings.rs`: add field to
  `SettingsPayload`, `settings_update` args and persistence path; clamp patch
  values to `0..=1048576`.
- `packages/contracts/src/schemas.ts`: add `serviceProbeBodyBytes` to
  `SettingsSchema`; patch schema accepts optional integer via partial extend.
- `apps/desktop/src/features/settings-form/SettingsForm.tsx`: add numeric field
  and patch handling.
- Tests in the same files plus `packages/contracts` / settings form tests as
  already organized.

## Task 1 — contracts and Rust settings field (TDD)

1. Add failing tests:
   - `packages/contracts` test for `SettingsSchema` accepting
     `serviceProbeBodyBytes` and `SettingsPatchSchema` rejecting string/float,
     accepting `0` and `1048576`.
   - Rust storage test for fresh schema having the new column/default and v4
     migration adding it.
2. Implement:
   - `SettingsSchema.serviceProbeBodyBytes: z.number().int()`.
   - `SettingsPatchSchema` stays `.partial()`; no default.
   - Rust `Settings` + `Default`.
   - `schema.sql`: `PRAGMA user_version = 5;` and add
     `service_probe_body_bytes INTEGER NOT NULL DEFAULT 32768` to `settings`.
   - `storage/mod.rs`: when version `< 5`, execute
     `ALTER TABLE settings ADD COLUMN service_probe_body_bytes INTEGER NOT NULL DEFAULT 32768;`
     then `PRAGMA user_version = 5;`.
   - `settings_from_row`: read column and clamp to `0..=1048576`.
3. Run focused tests:
   - `pnpm vitest run packages/contracts/src/...` (actual contract test path).
   - `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml storage:: -- --test-threads=1`.

## Task 2 — settings command and UI

1. Add failing tests:
   - Rust `settings_update` unit/integration coverage for clamping and `0`.
   - Settings form test that entering `serviceProbeBodyBytes` sends a patch.
2. Implement:
   - `SettingsPayload`: add `service_probe_body_bytes` serialized as
     `serviceProbeBodyBytes`.
   - `settings_update` signature: add `service_probe_body_bytes: Option<i64>`;
     reject non-`0..=1048576`? Per design clamp, not reject. Clamp before write.
   - `settings_repo::insert_row` / `update_row`: include column and param.
   - `SettingsForm`: add `serviceProbeBodyBytes` to `NumberField` and
     `NUMBER_FIELDS`; render numeric input with label `Service body bytes`,
     placeholder `32768`, hint `0 disables body read`; use existing draft and
     patch flow.
3. Run:
   - `pnpm test` (or focused vitest for settings form).
   - `cargo test ... -- --test-threads=1`.

## Task 3 — deep body check (TDD)

1. Add failing tests in `probe/service_check.rs`:
   - mock proxy sends fewer than N bytes then EOF -> false.
   - mock proxy sends N-1 bytes then stalls -> false within timeout.
   - mock proxy sends at least N bytes -> true.
   - exact N -> true.
   - non-2xx -> false.
   - env proxy variables set to dead proxy do not affect result.
2. Change `check_service_profile` to:
   - `check_service_profile(urls, proxy_url, timeout, body_bytes: usize)`.
   - Build explicit-proxy reqwest client with `.no_proxy()` and
     `.proxy(proxy.no_proxy(None))`.
   - Per URL future: send GET; require 2xx; if `body_bytes == 0` return true;
     otherwise read chunks with `tokio::time::timeout(timeout, async { ... })`
     covering send+status+body read; accumulate until `>= body_bytes`; on stream
     error/timeout/short body return false; EOF before N returns false.
   - Keep URL/body logging absent.
3. Run:
   - `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml probe::service_check -- --test-threads=1`.

## Task 4 — wire settings into probe and verify full suite

1. In `probe_http_phase`, convert
   `settings.service_probe_body_bytes.clamp(0, 1_048_576) as usize` and pass to
   `check_service_profile`.
2. Search for all `check_service_profile` callers and update tests.
3. Run full verification:
   - `pnpm test`
   - `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1` with test-only `TAURI_CONFIG`.
4. Manually smoke with a controlled mock/local proxy if feasible; otherwise
   document that operator must retest the bad SS/VLESS nodes.

## Rollback / safety

- No new network surface or logging of bodies.
- `serviceProbeBodyBytes = 0` restores old status-only behavior.
- Schema migration is additive only.
