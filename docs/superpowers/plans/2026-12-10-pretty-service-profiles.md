# Pretty Service Profiles Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make service profiles editable like subscriptions and resolve deep-probe and HTTP success-code settings per URL while preserving global defaults.

**Architecture:** Keep `service_profiles.test_urls` as the single JSON store, but change its canonical element from `string` to a rich object. Decode legacy flat strings on read, canonicalize rich entries on write, add one global deep-probe setting, and resolve effective check parameters in the probe layer before calling the existing per-service aggregate checker. UI gets one Add/Edit dialog and cards; command names, event shapes, and result granularity stay unchanged.

**Tech Stack:** TypeScript strict, React 19, Zustand 5, Zod 4, Tauri v2 commands, Rust, rusqlite/SQLite, reqwest, tokio, Vitest.

**Spec:**
- `docs/superpowers/specs/2026-12-10-pretty-service-profiles-design.md`
- `docs/backlog/2026-12-10-pretty-service-profiles-ready-spec.md`

## Global Constraints

- Canonical TS entry: `{ url: string; deepProbe: boolean; customBytes: boolean; bodyBytes?: number; customSuccessCodes: boolean; successCodes?: string }`.
- Rust field names: `deep_probe`, `custom_bytes`, `body_bytes`, `custom_success_codes`, `success_codes`; JSON keys are camelCase.
- Legacy flat `string[]` in `test_urls` must remain readable.
- Per-URL values override global defaults; `deepProbe: false` disables deep-probe only for that URL.
- Global deep-probe: TS `serviceDeepProbeEnabled`; Rust/SQLite `service_probe_deep_enabled`; default `true`.
- Existing global defaults remain: `serviceProbeBodyBytes` / `service_probe_body_bytes` = `32768`, clamped `0..=1048576`; `serviceSuccessStatusCodes` / `service_success_status_codes` = `""`, empty means any 2xx.
- SQLite migration is additive: `PRAGMA user_version` `7 -> 8`; column default `1`.
- Command names stay unchanged: `service_profile_list`, `service_profile_create`, `service_profile_update`, `service_profile_remove`, `settings_get`, `settings_update`.
- No new probe events, no per-URL result fields, no `isDefault` UI, no delete confirmation, no real-delay `generate_204` behavior change.
- No URL, body, raw config, or native error text in logs/events/dialog/result details. URL strings remain only in the required `test_urls` JSON.
- Every warn/error line keeps the existing safe-code format; never surface native error text in UI notices.

## Review Focus

- Legacy seeded DB with flat `test_urls` strings loads without data loss — tested in Task 3 (`decode_test_urls_accepts_legacy_strings`).
- Global deep-probe off must force every URL to status-only probing even when entries have custom bytes — tested in Task 4 (`global_deep_probe_off_forces_zero_body_bytes`).
- Custom success codes switch on with empty string must mean any 2xx, not inherit global codes — tested in Task 4 (`custom_empty_success_codes_mean_any_2xx`).
- Mixed per-URL rules must not leak one URL's byte/code settings to another URL — tested in Task 4 (`profile_applies_each_url_rule_independently`).
- Legacy migration remains idempotent with v1–v7 databases — tested in Task 2 (`migrates_v7_settings_to_service_probe_deep_enabled` plus updated version assertions).
- Failed settings toggle must roll back and show only a generic safe notice — covered by existing rollback tests/manual check in Task 7.

---

### Task 1: Shared contracts and settings defaults

**Files:**
- Modify: `apps/desktop/src-tauri/src/storage/defaults.json`
- Modify: `packages/contracts/src/schemas.ts`
- Modify: `packages/contracts/src/commands.ts`
- Test: `packages/contracts/src/schemas.test.ts`

**Interfaces:**
- Consumes: existing `DEFAULT_SETTINGS`, `SettingsSchema`, `SettingsPatchSchema`, `ServiceProfileSchema`, command schemas.
- Produces: exported `ServiceTestUrlSchema`, `ServiceTestUrlsSchema`, `ServiceTestUrl`; `Settings.serviceDeepProbeEnabled`; command args use `ServiceTestUrlsSchema`.

- [ ] **Step 1: Write failing contract tests**

Add assertions to `packages/contracts/src/schemas.test.ts`:

```ts
expect(
  ServiceProfileSchema.parse({
    id: "svc-1",
    name: "Test",
    testUrls: [{
      url: "https://example.com",
      deepProbe: false,
      customBytes: true,
      bodyBytes: 4096,
      customSuccessCodes: true,
      successCodes: "200,204",
    }],
    isEnabled: true,
    isDefault: false,
    createdAt: "2026-12-10T00:00:00.000Z",
    updatedAt: "2026-12-10T00:00:00.000Z",
  }).testUrls[0].deepProbe,
).toBe(false);

expect(DEFAULT_SETTINGS.serviceDeepProbeEnabled).toBe(true);
expect(SettingsPatchSchema.parse({ serviceDeepProbeEnabled: false })).toEqual({
  serviceDeepProbeEnabled: false,
});
expect(() =>
  ServiceTestUrlSchema.parse({
    url: "https://example.com",
    deepProbe: true,
    customBytes: true,
    bodyBytes: 1_048_577,
    customSuccessCodes: false,
  }),
).toThrow();
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `pnpm vitest run packages/contracts/src/schemas.test.ts`
Expected: FAIL on missing `serviceDeepProbeEnabled`, missing `ServiceTestUrlSchema`, and/or rejected `bodyBytes` bound.

- [ ] **Step 3: Add shared schemas and defaults**

In `apps/desktop/src-tauri/src/storage/defaults.json`, add `"service_probe_deep_enabled": true` next to `service_probe_body_bytes`.

In `packages/contracts/src/schemas.ts`:
- export `ServiceTestUrlSchema` with `url`, `deepProbe` default `true`, `customBytes` default `false`, optional integer `bodyBytes` clamped by schema to `0..=1048576`, `customSuccessCodes` default `false`, optional `successCodes`;
- export `ServiceTestUrlsSchema = z.array(ServiceTestUrlSchema)` and `type ServiceTestUrl`;
- replace the private `testUrls` string array with `ServiceTestUrlsSchema` in `ServiceProfileSchema`;
- add `serviceDeepProbeEnabled: z.boolean()` to `SettingsSchema` and `DEFAULT_SETTINGS`, sourced from `defaults.service_probe_deep_enabled`.

In `packages/contracts/src/commands.ts`, keep command names unchanged; use `ServiceTestUrlsSchema` for `service_profile_create` `testUrls` and `service_profile_update` optional `testUrls`.

- [ ] **Step 4: Update existing settings fixtures**

In `packages/contracts/src/schemas.test.ts`, add `serviceDeepProbeEnabled: true` to every full `Settings` fixture that currently lists all settings fields. Do not add it to `SettingsPatchSchema.parse({...})` cases that intentionally check untouched fields.

- [ ] **Step 5: Run tests to verify they pass**

Run: `pnpm vitest run packages/contracts/src/schemas.test.ts`
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add apps/desktop/src-tauri/src/storage/defaults.json packages/contracts/src/schemas.ts packages/contracts/src/commands.ts packages/contracts/src/schemas.test.ts
git commit -m "feat: add rich service URL contracts"
```

### Task 2: Rust settings model, storage migration, and command plumbing

**Files:**
- Modify: `apps/desktop/src-tauri/src/storage/schema.sql`
- Modify: `apps/desktop/src-tauri/src/storage/mod.rs`
- Modify: `apps/desktop/src-tauri/src/storage/models.rs`
- Modify: `apps/desktop/src-tauri/src/storage/repos.rs`
- Modify: `apps/desktop/src-tauri/src/commands/settings.rs`
- Test: `apps/desktop/src-tauri/src/storage/mod.rs`

**Interfaces:**
- Consumes: `defaults.json` from Task 1.
- Produces: `Settings.service_probe_deep_enabled: bool`, `SettingsPayload.service_probe_deep_enabled`, `settings_update(..., service_probe_deep_enabled: Option<bool>, ...)`; SQLite column `service_probe_deep_enabled`; schema version 8. Tauri maps TS `serviceDeepProbeEnabled` to this snake_case command argument.

- [ ] **Step 1: Write failing migration test**

Add to `apps/desktop/src-tauri/src/storage/mod.rs` tests:

```rust
#[test]
fn migrates_v7_settings_to_service_probe_deep_enabled() {
    let dir = tempfile::tempdir().unwrap();
    let conn = Connection::open(dir.path().join("v7-service-deep.db")).unwrap();
    conn.execute_batch(
        "PRAGMA user_version = 7;
         CREATE TABLE settings (id INTEGER PRIMARY KEY CHECK (id = 1),
           auto_refetch_enabled INTEGER NOT NULL DEFAULT 0,
           refetch_interval_minutes INTEGER NOT NULL DEFAULT 15,
           auto_test_enabled INTEGER NOT NULL DEFAULT 0,
           test_interval_minutes INTEGER NOT NULL DEFAULT 15,
           test_timeout_ms INTEGER NOT NULL DEFAULT 5000,
           service_probe_body_bytes INTEGER NOT NULL DEFAULT 32768,
           service_success_status_codes TEXT NOT NULL DEFAULT '',
           test_concurrency INTEGER NOT NULL DEFAULT 10,
           auto_reconnect_enabled INTEGER NOT NULL DEFAULT 0,
           reconnect_cooldown_seconds INTEGER NOT NULL DEFAULT 60,
           reconnect_instant_on_failed_test INTEGER NOT NULL DEFAULT 0,
           test_current_server_enabled INTEGER NOT NULL DEFAULT 0,
           test_current_server_interval_seconds INTEGER NOT NULL DEFAULT 30,
           ping_url TEXT NOT NULL DEFAULT 'x',
           local_proxy_port INTEGER NOT NULL DEFAULT 10808,
           proxy_exclusions TEXT NOT NULL DEFAULT '[]',
           system_proxy_enabled INTEGER NOT NULL DEFAULT 1);
         INSERT INTO settings (id) VALUES (1);",
    )
    .unwrap();

    migrate(&conn).unwrap();
    let version: i64 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    let value: i64 = conn
        .query_row(
            "SELECT service_probe_deep_enabled FROM settings WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(version, 8);
    assert_eq!(value, 1);

    migrate(&conn).unwrap();
    let value: i64 = conn
        .query_row(
            "SELECT service_probe_deep_enabled FROM settings WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(value, 1);
}
```

Update every existing migration test that asserts `user_version == 7` to assert `8`, because `migrate()` now ends at v8.

- [ ] **Step 2: Run tests to verify they fail**

Run with the required test-only config override:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml storage::tests -- --test-threads=1
```

Expected: FAIL because column and version do not exist.

- [ ] **Step 3: Add v8 schema and migration**

In `apps/desktop/src-tauri/src/storage/schema.sql`:
- change `PRAGMA user_version = 7;` to `8`;
- add `service_probe_deep_enabled INTEGER NOT NULL DEFAULT 1` to the `settings` table definition.

In `apps/desktop/src-tauri/src/storage/mod.rs`:
- after the `service_success_status_codes` migration check, detect whether `settings` has `service_probe_deep_enabled` via `PRAGMA table_info(settings)`;
- add `ALTER TABLE settings ADD COLUMN service_probe_deep_enabled INTEGER NOT NULL DEFAULT 1;` when missing;
- change final `PRAGMA user_version` from `7` to `8`;
- add the same column to the fallback fresh-database `CREATE TABLE settings` block in this file.

Do not change migration logic for any older version; additive columns keep old databases loadable.

- [ ] **Step 4: Plumb Rust settings field**

In `apps/desktop/src-tauri/src/storage/models.rs`:
- add `service_probe_deep_enabled: bool` to `SettingsDefaults`, `Settings`, and `Settings::default()` using `settings_defaults()`.

In `apps/desktop/src-tauri/src/storage/repos.rs`:
- read `service_probe_deep_enabled` from row in `settings_repo::get`;
- include the column and `value.service_probe_deep_enabled` in both `INSERT INTO settings` and `UPDATE settings` parameter lists.

In `apps/desktop/src-tauri/src/commands/settings.rs`:
- add `service_probe_deep_enabled` to `SettingsPayload` and its `From<Settings>` impl;
- add `service_probe_deep_enabled: Option<bool>` to `settings_update` after `service_success_status_codes`;
- apply it to `value.service_probe_deep_enabled` when `Some`.

- [ ] **Step 5: Run tests to verify they pass**

Run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1
```

Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add apps/desktop/src-tauri/src/storage/schema.sql apps/desktop/src-tauri/src/storage/mod.rs apps/desktop/src-tauri/src/storage/models.rs apps/desktop/src-tauri/src/storage/repos.rs apps/desktop/src-tauri/src/commands/settings.rs
git commit -m "feat: persist global service deep-probe setting"
```

### Task 3: Rich service URL JSON and service-profile commands

**Files:**
- Modify: `apps/desktop/src-tauri/src/storage/models.rs`
- Modify: `apps/desktop/src-tauri/src/service_profiles.rs`
- Modify: `apps/desktop/src-tauri/src/commands/service_profile.rs`
- Test: `apps/desktop/src-tauri/src/service_profiles.rs`

**Interfaces:**
- Consumes: `CommandError::InvalidInput`, `ServiceProfile.test_urls` as JSON text, contracts from Task 1.
- Produces: `storage::models::ServiceTestUrl`; `service_profiles::{decode_test_urls, validate_test_urls, canonical_test_urls_json}`.
  - `decode_test_urls(raw: &str) -> Vec<ServiceTestUrl>`: flat strings decode to default rich entries; malformed/unknown shape decodes to empty vec.
  - `validate_test_urls(urls: &[ServiceTestUrl]) -> bool`.
  - `canonical_test_urls_json(urls: &[ServiceTestUrl]) -> Result<String, serde_json::Error>`: clamps `body_bytes` to `0..=1048576`, drops optionals when their flag is off.

- [ ] **Step 1: Write failing service-profile JSON tests**

Add to `apps/desktop/src-tauri/src/service_profiles.rs` tests:

```rust
#[test]
fn decode_test_urls_accepts_legacy_strings() {
    let urls = super::decode_test_urls(r#"["https://a.example","https://b.example"]"#);
    assert_eq!(urls.len(), 2);
    assert_eq!(urls[0].url, "https://a.example");
    assert!(urls[0].deep_probe);
    assert!(!urls[0].custom_bytes);
    assert!(!urls[0].custom_success_codes);
}

#[test]
fn decode_test_urls_ignores_unknown_fields_and_rejects_bad_shape() {
    let decoded = super::decode_test_urls(
        r#"[{"url":"https://a.example","deepProbe":false,"customBytes":false,"customSuccessCodes":false,"extra":1}]"#,
    );
    assert_eq!(decoded.len(), 1);
    assert!(!decoded[0].deep_probe);
    assert!(super::decode_test_urls(r#"[{"url":123}]"#).is_empty());
}

#[test]
fn canonical_test_urls_json_clamps_bytes_and_drops_disabled_optionals() {
    let urls = vec![super::ServiceTestUrl {
        url: "https://a.example".to_string(),
        deep_probe: true,
        custom_bytes: false,
        body_bytes: Some(9_999_999),
        custom_success_codes: false,
        success_codes: Some("200".to_string()),
    }];
    let json = super::canonical_test_urls_json(&urls).unwrap();
    assert!(!json.contains("bodyBytes"));
    assert!(!json.contains("successCodes"));
    assert!(json.contains("\"deepProbe\":true"));
}

#[test]
fn validate_test_urls_accepts_https_and_rejects_bad_entries() {
    let good = super::ServiceTestUrl {
        url: "https://a.example".to_string(),
        deep_probe: true,
        custom_bytes: false,
        body_bytes: None,
        custom_success_codes: false,
        success_codes: None,
    };
    assert!(super::validate_test_urls(&[good.clone()]));
    let bad = super::ServiceTestUrl { url: "http://a.example".to_string(), ..good };
    assert!(!super::validate_test_urls(&[]));
    assert!(!super::validate_test_urls(&[bad]));
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml service_profiles::tests -- --test-threads=1
```

Expected: FAIL because `ServiceTestUrl` and helpers do not exist.

- [ ] **Step 3: Add Rust rich-entry model**

In `apps/desktop/src-tauri/src/storage/models.rs`, add:

```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceTestUrl {
    pub url: String,
    pub deep_probe: bool,
    pub custom_bytes: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_bytes: Option<i64>,
    pub custom_success_codes: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub success_codes: Option<String>,
}
```

Use `#[serde(default)]` on the four booleans so partially rich rows still decode, and add explicit helper defaults: `deep_probe = true`, `custom_bytes = false`, `custom_success_codes = false`. The canonical writer must include the four booleans.

- [ ] **Step 4: Implement decode, validation, and canonical write helpers**

In `apps/desktop/src-tauri/src/service_profiles.rs`:
- implement `decode_test_urls` by trying `Vec<String>` first, then `Vec<ServiceTestUrl>`; return `Vec::new()` for any other shape;
- map legacy strings to `deep_probe: true`, `custom_bytes: false`, `body_bytes: None`, `custom_success_codes: false`, `success_codes: None`;
- implement `validate_test_urls` with non-empty list, `https://` prefix, and `reqwest::Url::parse`; duplicates remain allowed;
- implement `canonical_test_urls_json` by cloning each entry, clamping `body_bytes` with `clamp(0, 1_048_576)`, clearing `body_bytes` when `custom_bytes == false`, clearing `success_codes` when `custom_success_codes == false`, then `serde_json::to_string`.

Keep seed profiles flat (`serde_json::to_string(&["https://..."])`); the decoder supports them.

- [ ] **Step 5: Wire service-profile commands**

In `apps/desktop/src-tauri/src/commands/service_profile.rs`:
- change `ServiceProfilePayload.test_urls`, create payload, and update payload to `Vec<ServiceTestUrl>`;
- decode DB JSON with `decode_test_urls` in `From<ServiceProfile>`;
- call `validate_test_urls(&test_urls)` before create/update;
- save `canonical_test_urls_json(&test_urls)?` on create/update;
- keep `InvalidInput` as the only error for malformed names/URLs/JSON.

- [ ] **Step 6: Run tests to verify they pass**

Run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1
```

Expected: PASS.

- [ ] **Step 7: Commit**

```bash
git add apps/desktop/src-tauri/src/storage/models.rs apps/desktop/src-tauri/src/service_profiles.rs apps/desktop/src-tauri/src/commands/service_profile.rs
git commit -m "feat: store per-URL service probe settings"
```

### Task 4: Probe resolution and per-URL service checks

**Files:**
- Create: `apps/desktop/src-tauri/src/probe/service_urls.rs`
- Modify: `apps/desktop/src-tauri/src/probe/mod.rs`
- Modify: `apps/desktop/src-tauri/src/probe/service_check.rs`
- Modify: `apps/desktop/src-tauri/src/probe/cycle.rs`
- Test: `apps/desktop/src-tauri/src/probe/service_urls.rs`, `apps/desktop/src-tauri/src/probe/service_check.rs`

**Interfaces:**
- Consumes: `ServiceTestUrl` from Task 3, `Settings` from Task 2, `parse_status_codes` from `probe::service_check`.
- Produces: `probe::service_urls::resolve_service_urls(entries: &[ServiceTestUrl], settings: &Settings) -> Vec<ResolvedServiceUrl>`; `probe::service_check::ResolvedServiceUrl { url: String, body_bytes: usize, accepted_codes: Vec<u16> }`; `check_service_profile(&[ResolvedServiceUrl], proxy, timeout) -> ServiceCheckOutcome`.

- [ ] **Step 1: Write failing resolution tests**

Create `apps/desktop/src-tauri/src/probe/service_urls.rs` with tests:

```rust
#[test]
fn global_deep_probe_off_forces_zero_body_bytes() {
    let mut settings = Settings::default();
    settings.service_probe_deep_enabled = false;
    settings.service_probe_body_bytes = 32768;
    let entries = vec![ServiceTestUrl {
        url: "https://a.example".to_string(),
        deep_probe: true,
        custom_bytes: true,
        body_bytes: Some(4096),
        custom_success_codes: false,
        success_codes: None,
    }];
    let resolved = super::resolve_service_urls(&entries, &settings);
    assert_eq!(resolved[0].body_bytes, 0);
}

#[test]
fn custom_empty_success_codes_mean_any_2xx() {
    let mut settings = Settings::default();
    settings.service_success_status_codes = "301,302".to_string();
    let entries = vec![ServiceTestUrl {
        url: "https://a.example".to_string(),
        deep_probe: true,
        custom_bytes: false,
        body_bytes: None,
        custom_success_codes: true,
        success_codes: Some(String::new()),
    }];
    let resolved = super::resolve_service_urls(&entries, &settings);
    assert!(resolved[0].accepted_codes.is_empty());
}

#[test]
fn custom_body_bytes_override_global_and_clamp() {
    let mut settings = Settings::default();
    settings.service_probe_body_bytes = 1000;
    let entries = vec![ServiceTestUrl {
        url: "https://a.example".to_string(),
        deep_probe: true,
        custom_bytes: true,
        body_bytes: Some(2_000_000),
        custom_success_codes: false,
        success_codes: None,
    }];
    let resolved = super::resolve_service_urls(&entries, &settings);
    assert_eq!(resolved[0].body_bytes, 1_048_576);
}
```

Expected resolver semantics:
- `deep_probe = settings.service_probe_deep_enabled && entry.deep_probe`;
- body bytes follow the spec formula exactly: if global deep-probe is on and `custom_bytes` is on, use the clamped custom value or the clamped global default when `bodyBytes` is absent; else if global deep-probe is on and `entry.deep_probe` is on, use the clamped global value; else `0`;
- accepted codes come from `entry.success_codes` when `custom_success_codes`, otherwise from `settings.service_success_status_codes`; both use `parse_status_codes`;
- empty accepted codes means any 2xx.

- [ ] **Step 2: Run tests to verify they fail**

Run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml probe::service_urls::tests -- --test-threads=1
```

Expected: FAIL because module and function do not exist.

- [ ] **Step 3: Implement resolver**

In `apps/desktop/src-tauri/src/probe/mod.rs`, declare `pub mod service_urls;`.

In `apps/desktop/src-tauri/src/probe/service_urls.rs`, implement `resolve_service_urls` exactly as the resolver semantics above. Use `parse_status_codes`; do not log URLs or parsed codes.

- [ ] **Step 4: Change service checker to per-URL values**

In `apps/desktop/src-tauri/src/probe/service_check.rs`:
- define `ResolvedServiceUrl { url: String, body_bytes: usize, accepted_codes: Vec<u16> }`;
- change `check_service_profile` signature to `urls: &[ResolvedServiceUrl], proxy_url: &str, timeout: Duration`;
- in each URL check use `entry.body_bytes` and `entry.accepted_codes` instead of outer parameters;
- keep aggregate latency, first failing fixed code/message, explicit proxy, and one timeout per request unchanged.

Update existing tests in this file to build `ResolvedServiceUrl` values. Add:

```rust
#[tokio::test]
async fn profile_applies_each_url_rule_independently() {
    // Use existing mock-proxy helpers: URL A returns 200 with short body and
    // body_bytes = 0; URL B returns 200 with body_bytes = 16.
    // Assert A passes, B fails with failure_code == Some("body_too_short"),
    // and aggregate reachable == false.
}
```

- [ ] **Step 5: Wire cycle to decoder and resolver**

In `apps/desktop/src-tauri/src/probe/cycle.rs`:
- import `decode_test_urls` and `resolve_service_urls`;
- in `probe_http_phase`, replace the single global `body_bytes`/`accepted_codes` computation with:
  - `let entries = decode_test_urls(&service.test_urls);`
  - `let resolved = resolve_service_urls(&entries, settings);`
  - `check_service_profile(&resolved, proxy_url, timeout).await`;
- leave `measure_delay` and the delay GET logic untouched.

- [ ] **Step 6: Run tests to verify they pass**

Run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1
```

Expected: PASS.

- [ ] **Step 7: Commit**

```bash
git add apps/desktop/src-tauri/src/probe/mod.rs apps/desktop/src-tauri/src/probe/service_urls.rs apps/desktop/src-tauri/src/probe/service_check.rs apps/desktop/src-tauri/src/probe/cycle.rs
git commit -m "feat: resolve service probe checks per URL"
```

### Task 5: Service profile cards and Add/Edit dialog

**Files:**
- Create: `apps/desktop/src/features/service-profile-editor/service-test-urls.ts`
- Create: `apps/desktop/src/features/service-profile-editor/service-test-urls.test.ts`
- Create: `apps/desktop/src/features/service-profile-editor/ServiceProfileDialog.tsx`
- Create: `apps/desktop/src/features/service-profile-editor/ServiceProfileEditor.test.tsx`
- Modify: `apps/desktop/src/features/service-profile-editor/ServiceProfileEditor.tsx`
- Test: `apps/desktop/src/features/service-profile-editor/service-test-urls.test.ts`, `apps/desktop/src/features/service-profile-editor/ServiceProfileEditor.test.tsx`

**Interfaces:**
- Consumes: `ServiceProfile`, `ServiceTestUrl`, `DEFAULT_SETTINGS` from `@mglaroute/contracts`; typed `invoke`.
- Produces:
  - `export type ServiceTestUrlDraft = { url: string; deepProbe: boolean; customBytes: boolean; bodyBytes: string; customSuccessCodes: boolean; successCodes: string }`;
  - `export function serviceTestUrlToDraft(entry: ServiceTestUrl): ServiceTestUrlDraft`;
  - `export function draftToServiceTestUrl(draft: ServiceTestUrlDraft): ServiceTestUrl`;
  - `export function makeServiceTestUrlDraft(): ServiceTestUrlDraft`;
  - `ServiceProfileDialog` props: `{ open: boolean; mode: "add" | "edit"; profile: ServiceProfile | null; onClose: () => void; onSaved: (saved: ServiceProfile) => void }`.

- [ ] **Step 1: Write failing frontend helper tests**

Create `apps/desktop/src/features/service-profile-editor/service-test-urls.test.ts`:

```ts
import { describe, expect, it } from "vitest";
import { draftToServiceTestUrl, serviceTestUrlToDraft } from "./service-test-urls";

describe("service test URL drafts", () => {
  it("strips disabled optional fields on save", () => {
    expect(
      draftToServiceTestUrl({
        url: "https://a.example",
        deepProbe: true,
        customBytes: false,
        bodyBytes: "4096",
        customSuccessCodes: false,
        successCodes: "301",
      }),
    ).toEqual({
      url: "https://a.example",
      deepProbe: true,
      customBytes: false,
      customSuccessCodes: false,
    });
  });

  it("round-trips rich stored entries into editable drafts", () => {
    const entry = {
      url: "https://a.example",
      deepProbe: false,
      customBytes: true,
      bodyBytes: 4096,
      customSuccessCodes: true,
      successCodes: "200,204",
    };
    expect(serviceTestUrlToDraft(entry)).toEqual({
      url: entry.url,
      deepProbe: false,
      customBytes: true,
      bodyBytes: "4096",
      customSuccessCodes: true,
      successCodes: "200,204",
    });
  });
});
```

- [ ] **Step 2: Run helper tests to verify they fail**

Run: `pnpm vitest run apps/desktop/src/features/service-profile-editor/service-test-urls.test.ts`
Expected: FAIL because the helper module does not exist.

- [ ] **Step 3: Write failing component tests**

Create `apps/desktop/src/features/service-profile-editor/ServiceProfileEditor.test.tsx`. Mock `invoke` and `useAppStore` with a fake store state. Add assertions:

```tsx
it("opens add dialog and saves a rich profile", async () => {
  render(<ServiceProfileEditor />);
  fireEvent.click(screen.getByTestId("open-add-profile"));
  fireEvent.change(screen.getByTestId("profile-name"), { target: { value: "Test" } });
  fireEvent.change(screen.getByTestId("service-url-0"), {
    target: { value: "https://a.example" },
  });
  fireEvent.click(screen.getByTestId("save-service-profile"));
  await waitFor(() => {
    expect(invoke).toHaveBeenCalledWith("service_profile_create", {
      name: "Test",
      testUrls: [{
        url: "https://a.example",
        deepProbe: true,
        customBytes: false,
        customSuccessCodes: false,
      }],
    });
  });
});

it("prefills edit dialog with stored per-URL settings", async () => {
  // Mock service_profile_list with one rich profile row.
  render(<ServiceProfileEditor />);
  await screen.findByText("Test");
  fireEvent.click(screen.getByTestId("edit-profile-svc-1"));
  expect((screen.getByTestId("service-url-0") as HTMLInputElement).value)
    .toBe("https://a.example");
  expect((screen.getByTestId("service-custom-codes-0") as HTMLInputElement).value)
    .toBe("200,204");
});

it("enable toggle patches only isEnabled", async () => {
  // Mock service_profile_list with one row.
  render(<ServiceProfileEditor />);
  fireEvent.click(await screen.findByRole("switch", { name: "Enable Test" }));
  await waitFor(() => {
    expect(invoke).toHaveBeenCalledWith("service_profile_update", {
      id: "svc-1",
      isEnabled: false,
    });
  });
});

it("shows generic notice when save fails", async () => {
  // Mock service_profile_create to reject with a raw native-looking string.
  render(<ServiceProfileEditor />);
  fireEvent.click(screen.getByTestId("open-add-profile"));
  fireEvent.change(screen.getByTestId("profile-name"), { target: { value: "Test" } });
  fireEvent.change(screen.getByTestId("service-url-0"), {
    target: { value: "https://a.example" },
  });
  fireEvent.click(screen.getByTestId("save-service-profile"));
  await waitFor(() => {
    expect(setNoticeMock).toHaveBeenCalledWith("Could not add service profile", "error");
  });
  expect(screen.queryByText(/native|sqlite|os error/i)).toBeNull();
});
```

Add `data-testid="open-add-profile"`, `data-testid="profile-name"`, `data-testid="service-url-0"`, `data-testid="service-custom-codes-0"`, `data-testid="edit-profile-${profile.id}"`, and `data-testid="save-service-profile"` in the UI. Use `aria-label="Enable ${profile.name}"` for the existing enable switch.

- [ ] **Step 4: Run component tests to verify they fail**

Run: `pnpm vitest run apps/desktop/src/features/service-profile-editor/ServiceProfileEditor.test.tsx`
Expected: FAIL because card/dialog do not exist.

- [ ] **Step 5: Implement draft helpers**

In `service-test-urls.ts`:
- `makeServiceTestUrlDraft` returns one HTTPS-empty row with `deepProbe: true`, both custom flags false, and empty string fields;
- `serviceTestUrlToDraft` maps missing optionals to empty strings;
- `draftToServiceTestUrl` trims URL/codes, clamps numeric `bodyBytes` to `0..=1048576`, treats unparsable bytes as `0`, includes `bodyBytes` only when `customBytes`, includes `successCodes` only when `customSuccessCodes`;
- never logs drafts or URLs.

- [ ] **Step 6: Implement modal and card list**

Create `ServiceProfileDialog.tsx` using existing `Dialog`, `Button`, `Input`, `Switch`, `Textarea` or field primitives:
- one modal for `add` and `edit`; remount on open/profile change so form state is fresh;
- fields: profile name, URL rows, `Add URL`, `Remove`;
- each URL row: URL input, `Deep probe` switch, `Custom bytes` switch + numeric input shown only when on, `Custom codes` switch + text input shown only when on;
- save calls `service_profile_create` in add mode and `service_profile_update` with `{ id, name, testUrls }` in edit mode;
- block repeated save with a local saving guard; close only after typed response validates;
- show only these generic notices: `Could not add service profile`, `Could not update service profile`, `Could not remove service profile`, `Could not load service profiles`; use inline errors `Enter a profile name.` and `Add at least one test URL.`; never render native error text;
- do not expose `isDefault` in the dialog.

Rewrite `ServiceProfileEditor.tsx`:
- keep `service_profile_list` on mount and after save/delete;
- replace inline create form and `<ul>` rows with one card per profile;
- card shows name, URL count, Enable switch, Edit button, Delete button;
- clicking Edit opens the dialog with `{ mode: "edit", profile }`; Add opens `{ mode: "add", profile: null }`;
- onSaved updates the matching store row by id in edit mode or appends the returned row in add mode.

- [ ] **Step 7: Run tests to verify they pass**

Run:

```bash
pnpm vitest run apps/desktop/src/features/service-profile-editor/service-test-urls.test.ts apps/desktop/src/features/service-profile-editor/ServiceProfileEditor.test.tsx
pnpm --filter @mglaroute/desktop exec tsc --noEmit
```

Expected: PASS, with no TypeScript errors from dialog props or contract types.

- [ ] **Step 8: Commit**

```bash
git add apps/desktop/src/features/service-profile-editor
git commit -m "feat: edit service profiles in one dialog"
```

### Task 6: Settings form labels and global deep-probe toggle

**Files:**
- Create: `apps/desktop/src/features/settings-form/service-probe-fields.ts`
- Create: `apps/desktop/src/features/settings-form/service-probe-fields.test.ts`
- Modify: `apps/desktop/src/features/settings-form/SettingsForm.tsx`
- Test: `apps/desktop/src/features/settings-form/service-probe-fields.test.ts`

**Interfaces:**
- Consumes: `Settings`, `SettingsPatch` from `@mglaroute/contracts`.
- Produces: `SERVICE_PROBE_FIELD_LABELS = { deepProbeEnabled: "Deep probe enabled"; bodyBytes: "Default service body bytes"; successCodes: "Default successful HTTP status codes" }`; `serviceProbeTogglePatch(checked: boolean): SettingsPatch`.

- [ ] **Step 1: Write failing labels/patch test**

Create `apps/desktop/src/features/settings-form/service-probe-fields.test.ts`:

```ts
import { describe, expect, it } from "vitest";
import { SERVICE_PROBE_FIELD_LABELS, serviceProbeTogglePatch } from "./service-probe-fields";

describe("service probe settings fields", () => {
  it("uses default-oriented labels", () => {
    expect(SERVICE_PROBE_FIELD_LABELS).toEqual({
      deepProbeEnabled: "Deep probe enabled",
      bodyBytes: "Default service body bytes",
      successCodes: "Default successful HTTP status codes",
    });
  });

  it("patches only the global deep-probe flag", () => {
    expect(serviceProbeTogglePatch(false)).toEqual({ serviceDeepProbeEnabled: false });
  });
});
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `pnpm vitest run apps/desktop/src/features/settings-form/service-probe-fields.test.ts`
Expected: FAIL because the helper module does not exist.

- [ ] **Step 3: Implement helper and wire form fields**

Create `service-probe-fields.ts` with exact labels and patch helper.

In `SettingsForm.tsx`:
- add `serviceDeepProbeEnabled` to the boolean toggle key union and toggle handler;
- render a `ToggleRow` titled `Deep probe enabled` with hint `When off, service URLs are checked by HTTP status only` before the byte/count fields;
- change `Service body bytes` to `Default service body bytes` and append hint `Per-URL custom bytes override this`;
- change `Successful HTTP status codes` to `Default successful HTTP status codes` and append hint `Per-URL custom codes override this`;
- keep persisted keys unchanged (`serviceProbeBodyBytes`, `serviceSuccessStatusCodes`);
- on toggle failure, use the existing rollback path and generic notice; do not show raw native error text.

- [ ] **Step 4: Run tests and type-check**

Run:

```bash
pnpm vitest run apps/desktop/src/features/settings-form/service-probe-fields.test.ts
pnpm --filter @mglaroute/desktop exec tsc --noEmit
```

Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src/features/settings-form
git commit -m "feat: label service probe defaults and add global switch"
```

### Task 7: Documentation, full verification, and manual smoke

**Files:**
- Modify: `AGENTS.md`
- Modify: `docs/backlog/2026-12-09-backlog-ready-specs.md`
- Test: full JS and Rust suites

**Interfaces:**
- Consumes: all previous tasks.
- Produces: repository status documentation matching shipped behavior; verified branch ready for review.

- [ ] **Step 1: Update durable docs**

In root `AGENTS.md`, add a short Status entry for Pretty Service Profiles: rich service URL JSON, Add/Edit dialog, global deep-probe flag, `user_version = 8`, per-URL body/code overrides, and aggregate results unchanged.

In `docs/backlog/2026-12-09-backlog-ready-specs.md`, mark Item 3 (global successful HTTP status codes) complete if it is still unchecked; implementation already exists.

Keep the accepted design and ready spec as-is unless a verified behavior differs from them.

- [ ] **Step 2: Run full JS suite**

Run: `pnpm test`
Expected: PASS.

- [ ] **Step 3: Run full Rust suite**

Run:

```powershell
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1
```

Expected: PASS.

- [ ] **Step 4: Run desktop type-check/build**

Run: `pnpm --filter @mglaroute/desktop build`
Expected: PASS with no TypeScript or Vite build errors.

- [ ] **Step 5: Manual smoke**

Check in the running desktop app:
- existing flat seeded profiles still list URLs;
- Add profile opens modal, saves, and creates a card;
- Edit prefills name and all per-URL switches/inputs, saves, and updates the same card;
- Enable/Delete still work;
- settings show `Deep probe enabled`, `Default service body bytes`, `Default successful HTTP status codes`;
- turning global deep-probe off and running a test still checks status codes only;
- no URL, body, native error text, or config appears in notices, logs, events, or availability rows.

- [ ] **Step 6: Commit**

```bash
git add AGENTS.md docs/backlog/2026-12-09-backlog-ready-specs.md
git commit -m "docs: record pretty service profiles behavior"
```

## Self-review

Spec coverage:
- Cards + Add/Edit dialog: Task 5.
- Rich `test_urls` JSON and legacy decode: Tasks 1, 3, 5.
- Global deep-probe flag, defaults, labels, persistence: Tasks 1, 2, 6.
- Per-URL deep-probe/body/code overrides and resolution: Tasks 3, 4.
- Aggregate results, unchanged commands/events/real-delay: Tasks 3, 4, 7 verification.
- Safe logs/errors and no raw leakage: Tasks 3–6 and manual smoke in Task 7.
- Migration v7→v8 and docs: Tasks 2, 7.
