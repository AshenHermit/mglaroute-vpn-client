# Settings Pass — Defaults Single File, Regrouped UI, Remembered Section

Date: 2026-12-09
Branch: `feature/pretty-settings`
Backlog:
- [ ] вывести все дефолтные настройки в отдельный файл (оператор правит ОДИН файл, чтобы сменить дефолты приложения)
- [ ] UI настроек понятнее, сгруппирован, с описаниями (как на скриншоте), флаг и его числовая переменная рядом
- [ ] вкладка настроек запоминает последний раздел и открывает его при следующем открытии

Three independent subagents run these tasks. Task A, B, C touch different files except
`SettingsForm.tsx` (A adds no UI, B rewrites UI, C touches `Settings.tsx` + `ui.store.ts`).
B and C do not touch the same files. A only touches storage/contracts.

---

## Task 1 — All default settings in one file (A)

**Goal (user words):** "они должны быть реально в одном файле, чтобы я могу отредактировать
один файл и поменять дефолтные настройки для приложения".

**Single source file:** `apps/desktop/src-tauri/src/storage/defaults.json`

Both languages read this exact file:
- Rust: `include_str!("defaults.json")` + `serde_json::from_str` in `Settings::default()`.
- TS: `import defaults from "../../../apps/desktop/src-tauri/src/storage/defaults.json"`
  (or a re-export) via `resolveJsonModule` (already enabled in `tsconfig.base.json:14`).

**File content** (keys = Rust snake_case = SQLite column):

```json
{
  "auto_refetch_enabled": false,
  "refetch_interval_minutes": 15,
  "auto_test_enabled": false,
  "test_interval_minutes": 15,
  "test_current_server_enabled": false,
  "test_current_server_interval_seconds": 30,
  "test_timeout_ms": 5000,
  "service_probe_body_bytes": 32768,
  "test_concurrency": 10,
  "auto_reconnect_enabled": false,
  "reconnect_cooldown_seconds": 60,
  "reconnect_instant_on_failed_test": false,
  "ping_url": "https://www.google.com/generate_204",
  "local_proxy_port": 10808,
  "proxy_exclusions": "[]",
  "system_proxy_enabled": true
}
```

### Steps

1. **Create** `apps/desktop/src-tauri/src/storage/defaults.json` with the JSON above.

2. **Rust model** `apps/desktop/src-tauri/src/storage/models.rs`:
   - Add a private `#[derive(Deserialize)]` struct `SettingsDefaults` (same field names/types as
     `Settings`, minus the `id`), and
     `pub fn settings_defaults() -> SettingsDefaults` that does
     `serde_json::from_str(include_str!("defaults.json")).expect("embedded settings defaults")`.
     (Cache with `OnceLock` optional; not required.)
   - Rewrite `impl Default for Settings` (`:144-164`) to build every field from `settings_defaults()`.
   - Keep `DEFAULT_REFETCH_MINUTES` (`:6`) but change it to read
     `settings_defaults().refetch_interval_minutes` is not a const — instead leave the const OR
     replace its uses with the JSON value. Simplest: delete the const and use
     `settings_defaults().refetch_interval_minutes` at its two call sites (`:34`), and update the
     test at `:235` to `assert_eq!(settings_defaults().refetch_interval_minutes, 15)`.
     (Only if the `Subscription::default()` const context allows a fn call — it does, it's not const.)

3. **SQLite schema** `apps/desktop/src-tauri/src/storage/schema.sql:64-82`:
   - The `settings` table DEFAULTs duplicate the JSON. Remove the inline DEFAULTs from the
     `settings` columns OR keep them only as a fallback. Because `settings_repo::get` inserts an
     explicit full row from `Settings::default()` (`repos.rs:453-463`), the column DEFAULTs are
     never the source of truth for a real row. **Keep the schema as-is but add a comment** that
     `defaults.json` is authoritative and the SQL DEFAULTs must match. A drift test (step 7)
     enforces the match. Do NOT restructure the schema (migrations depend on column order).

4. **Migrations** `apps/desktop/src-tauri/src/storage/mod.rs`: the `ALTER TABLE ... DEFAULT <n>`
   literals (`:12, :37, :59-60, :82`) also duplicate values. Leave them (they are historical
   migrations; changing them is wrong for existing DBs). The drift test (step 7) will assert
   these historical migration defaults still equal the JSON for the columns they introduce —
   since those columns never change default, this is a guard, not a coupling.

5. **TS defaults** `packages/contracts/src/schemas.ts`:
   - Add `import defaults from "../../../apps/desktop/src-tauri/src/storage/defaults.json";`
     (verify the relative path resolves from `packages/contracts/src`; adjust depth).
   - Replace `testConcurrency.default(10)` (`:103`) with
     `testConcurrency.default(defaults.test_concurrency)`.
   - Export `export const DEFAULT_SETTINGS = defaults;` from `schemas.ts` (re-exported in
     `index.ts`) so the UI/other code can read defaults from the same file.

6. **UI placeholders** `apps/desktop/src/features/settings-form/SettingsForm.tsx`: the
   `placeholder` strings (`:209,215,224,230,239,247,253,264,278`) are cosmetic hints, not
   defaults. Leave them, OR replace numeric ones with `String(DEFAULT_SETTINGS.<field>)` where it
   makes sense. Task B will touch this file; to avoid a merge conflict, **Task A does not edit
   SettingsForm.tsx**. Instead A only exports `DEFAULT_SETTINGS`; Task B uses it for placeholders.

7. **Drift test** — Rust `apps/desktop/src-tauri/src/storage/models.rs` tests:
   - `fn embedded_defaults_parse()` — `settings_defaults()` returns; assert a couple of spot
     values and that `Settings::default()` equals a hand-built expected struct.
   - `fn schema_defaults_match_embedded_json()` — parse `include_str!("schema.sql")`, extract the
     `settings` CREATE TABLE DEFAULT values, assert each equals the corresponding JSON field. This
     is the guard that keeps SQL and JSON in sync. (Implement a small parser over the `settings`
     table block `:64-82`; keep it simple: `contains` checks per column.)
   - TS: extend `packages/contracts/src/schemas.test.ts` — `SettingsSchema.parse(DEFAULT_SETTINGS)`
     succeeds; and `DEFAULT_SETTINGS.testConcurrency === 10`.

8. **Verify**:
   - `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1` with the
     `TAURI_CONFIG` override from AGENTS.md.
   - `pnpm --filter @mglaroute/contracts test` (or `pnpm test`).

### Acceptance for A
Editing only `apps/desktop/src-tauri/src/storage/defaults.json` changes the default for both a
fresh Rust `Settings::default()` and the TS `DEFAULT_SETTINGS`. Drift tests pass.

---

## Task 2 — Regrouped, described settings UI (B)

**Goal:** settings look like the screenshot — grouped cards, each row has a title, a short
description, and its control; each boolean flag and its numeric value sit on the same row.

### Reference layout (from screenshot)
- Each group is a `Card` with a `CardTitle` heading.
- Each setting row: left column = bold title + muted description below; right column = control
  (Switch / NumberInput). Flag + its number share one row (number shown only when flag on, or
  always but disabled when off — match existing `testCurrentServerEnabled` pattern at
  `SettingsForm.tsx:186-221`).

### Groups (map the 16 fields)
1. **Subscriptions** — `autoRefetchEnabled` (+ hidden `refetchIntervalMinutes`).
2. **Testing** — `autoTestEnabled`, `testIntervalMinutes`; `testCurrentServerEnabled` +
   `testCurrentServerIntervalSeconds` (same row); `testTimeoutMs`; `serviceProbeBodyBytes`;
   `testConcurrency`.
3. **Connection** — `autoReconnectEnabled`, `reconnectCooldownSeconds`, `reconnectInstantOnFailedTest`;
   `systemProxyEnabled`; `localProxyPort`; `pingUrl`; `proxyExclusions`.

### Steps
1. Add a `CardDescription` to `apps/desktop/src/components/ui/card.tsx` (muted small text).
2. Create a local `SettingRow` component in `SettingsForm.tsx`:
   `{ title, description, children, htmlFor? }` → flex row, title+description left, control right.
3. Create a local `SettingGroup` = `Card` + `CardHeader`(`CardTitle`) + `CardContent` with rows
   separated by `border-b`.
4. Rewrite the flat grid (`SettingsForm.tsx:174-281`) into three `SettingGroup`s using `SettingRow`.
   Keep the existing `Switch`/`NumberInput`/`Input` behaviour, optimistic toggle, rollback,
   `setNumber`/`setText`, and the disabled-when-off rule for the current-server interval.
5. Placeholders may use `DEFAULT_SETTINGS` from Task A.
6. Keep container-query test (`settings-form.test.tsx:252`) valid — keep `@container` and a
   responsive layout class; adjust the test if the class name changes.
7. Update `settings-form.test.tsx`:
   - Existing 14 tests must still pass (behaviour unchanged, only layout).
   - Add: `renders three setting groups with headings`; `pairs each flag with its numeric input in
     one row` (e.g. `testCurrentServerEnabled` switch and `testCurrentServerIntervalSeconds` input
     share an ancestor row).
8. **Verify** `pnpm --filter @mglaroute/desktop test` (settings-form suite).

### Acceptance for B
Settings render as grouped cards with descriptions; a flag and its number are in one row;
existing settings-form tests pass plus new grouping tests.

---

## Task 3 — Remember last settings section (C)

**Goal:** the settings tab reopens the last section the user had selected.

### Files
- `apps/desktop/src/pages/Settings.tsx:26` — `useState<SettingsTab>("subscriptions")` → read from store.
- `apps/desktop/src/stores/ui.store.ts` — add `settingsTab` to persisted UI preferences.
- `apps/desktop/src/stores/ui.store.test.ts` — extend persisted-key assertions.

### Steps
1. In `ui.store.ts`, add `settingsTab: SettingsTab` (type local, `"subscriptions" |
   "serviceProfiles" | "routing" | "settings" | "updates"`), default `"subscriptions"`, setter
   `setSettingsTab`. Add to `partialize` (`:37-40`) so it persists under `mglaroute-ui`.
   Add a `version: 1` + `migrate` if you want safe upgrade; optional — absence of the key falls
   back to default on read.
2. In `Settings.tsx`, replace the local `useState` with
   `const tab = useUiStore((s) => s.settingsTab); const setTab = useUiStore((s) => s.setSettingsTab);`
   (keep the `as SettingsTab` cast on `onValueChange`).
3. Validate: on read, if the persisted value is not one of the 5 ids, fall back to
   `"subscriptions"` (guard against a stale value after a tab is removed).
4. Update `ui.store.test.ts`:
   - persisted key set now includes `settingsTab`.
   - still no `vless://`/`rawConfig` (keep the secret-free assertion).
   - add: `remembers the last settings tab` — set to `"routing"`, rehydrate, read back.
5. Update `settings-page.test.tsx`: assert the page renders the remembered tab (mock store or
   pre-seed `mglaroute-ui` localStorage with `settingsTab`).
6. **Verify** `pnpm --filter @mglaroute/desktop test`.

### Acceptance for C
Close/open settings → last section restored; invalid/stale id → Subscriptions; localStorage stays
secret-free.

---

## Sequencing for three subagents
- **A** — files: `defaults.json` (new), `models.rs`, `schemas.ts`, `index.ts`, `schemas.test.ts`.
- **B** — files: `card.tsx`, `SettingsForm.tsx`, `settings-form.test.tsx`. Reads `DEFAULT_SETTINGS`
  from A. If A is not merged yet, B can hardcode nothing and import the constant once A lands;
  run B after A's `DEFAULT_SETTINGS` export exists, or B skips using it (placeholders stay strings).
- **C** — files: `ui.store.ts`, `ui.store.test.ts`, `Settings.tsx`, `settings-page.test.tsx`.

B and C are file-disjoint. A and B share only the read of `DEFAULT_SETTINGS` (A exports, B may
consume). All three can run in parallel if B does not block on A's constant (B treats it as
optional polish). Run verification per AGENTS.md.

## Verification commands (AGENTS.md)
- Rust: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1`
- JS: `pnpm test`
- CI is authoritative; local runs optional.
