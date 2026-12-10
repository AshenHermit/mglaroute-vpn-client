# Backlog Ready Spec — Pretty Service Profiles

## Verdict

READY WITH RISKS

## Source

Brief / backlog items:

- `редактирование профилей сервисов, чтобы работало как у subscriptions`
- `добавить настройку минимальных байт для deep-probe, в настройках профиля сервиса для url (будет флаг custom bytes для того чтобы активировать поле ввода и использовать для ссылки). и еще в настройках профиля сервиса можно указать для каких url делать deep-probe. в общих настройках будет флаг для deep-probe (на то должен ли он вообще работать глобально), и дефолтное количество байт там где не указан у url кастомное количество байт.`
- `глобальные success HTTP codes назвать дефолтными, а частные можно указать у service-profiles url`

Branch: `Pretty-Service-Profiles`.
Approved design: `docs/superpowers/specs/2026-12-10-pretty-service-profiles-design.md`.

Related issues: none checked; repository backlog has no existing issue for this
work. Existing backlog item
`docs/backlog/2026-12-09-backlog-ready-specs.md` → Item 3 implemented the global
success-code setting; that item is now stale and should be considered complete.

Related code:

- `apps/desktop/src/features/service-profile-editor/ServiceProfileEditor.tsx`
  — create-only inline form plus plain list.
- `apps/desktop/src/features/subscription-list/SubscriptionList.tsx`,
  `apps/desktop/src/features/subscription-list/SubscriptionDialog.tsx`
  — reference add/edit modal and card pattern.
- `packages/contracts/src/schemas.ts`, `packages/contracts/src/commands.ts`
  — service profile and settings schemas/command registry.
- `apps/desktop/src-tauri/src/commands/service_profile.rs`
  — service profile create/update/remove commands.
- `apps/desktop/src-tauri/src/storage/models.rs`,
  `apps/desktop/src-tauri/src/storage/repos.rs`, `schema.sql`, `mod.rs`
  — `test_urls` JSON storage and settings migration chain.
- `apps/desktop/src-tauri/src/probe/service_check.rs`,
  `apps/desktop/src-tauri/src/probe/cycle.rs`
  — global body-byte and success-code probe logic.
- `apps/desktop/src/features/settings-form/SettingsForm.tsx`
  — global settings UI.

## User Outcome

Operator can add and edit service profiles from one modal, edit each URL with
its own deep-probe behavior, custom body-byte minimum, and custom accepted HTTP
status codes. Global settings become explicit defaults and a global switch can
disable deep-probe for all service URLs.

## Problem

Current service profile UI only creates profiles. Existing profiles cannot be
renamed or have their URL lists edited from the UI. Body-byte and success-code
probe settings are global only. There is no way to disable deep-probe globally
or per URL, or to accept different HTTP codes for a specific URL.

## Scope

In:

- Replace the inline service-profile create form with a card list and a single
  `ServiceProfileDialog` for Add/Edit.
- Add per-entry settings inside `service_profiles.test_urls` JSON.
- Preserve legacy flat `string[]` `test_urls` on read.
- Add global `serviceDeepProbeEnabled` / `service_probe_deep_enabled`, default
  `true`, persisted by additive migration `user_version` 7 → 8.
- Relabel global `serviceProbeBodyBytes` and `serviceSuccessStatusCodes` UI as
  defaults; keep persisted keys unchanged.
- Resolve per-URL overrides at probe time; per-URL custom values override
  global defaults.
- Keep aggregate per-service results and all existing safe error codes.
- Add frontend, Rust, contract, and migration tests.

Out:

- No new SQLite table.
- No new Tauri command names or event shapes.
- No per-URL result rows, per-URL failure detail, or in-dialog retest.
- No `isDefault` UI control.
- No delete confirmation dialog.
- No real-delay `generate_204` probe behavior changes.
- No changing `parse_status_codes` grammar; explicit codes only, no ranges.
- No raw URL, body, config, or native error text in logs, events, or SQLite.

## Proposed Implementation Direction

Likely files/modules:

- `packages/contracts/src/schemas.ts` — add `ServiceTestUrlSchema`, change
  `ServiceProfileSchema.testUrls`, add `serviceDeepProbeEnabled`.
- `packages/contracts/src/commands.ts` — use `ServiceTestUrlSchema` in
  `service_profile_create` / `service_profile_update` args.
- `apps/desktop/src-tauri/src/storage/models.rs` — add `ServiceTestUrl` model
  and settings field.
- `apps/desktop/src-tauri/src/storage/schema.sql` — add
  `service_probe_deep_enabled` column and `user_version = 8`.
- `apps/desktop/src-tauri/src/storage/mod.rs` — v7→v8 additive migration and
  tests.
- `apps/desktop/src-tauri/src/storage/repos.rs` — read/write new settings
  column and rich `test_urls` JSON.
- `apps/desktop/src-tauri/src/commands/service_profile.rs` — payloads,
  validation, legacy decode.
- `apps/desktop/src-tauri/src/commands/settings.rs` — new default setting in
  payload/patch.
- `apps/desktop/src-tauri/src/probe/service_check.rs` — accept per-URL
  effective bytes/codes.
- `apps/desktop/src-tauri/src/probe/cycle.rs` — resolve defaults/overrides
  before calling `check_service_profile`.
- `apps/desktop/src/features/service-profile-editor/ServiceProfileEditor.tsx`
  — card list and dialog wiring.
- New `apps/desktop/src/features/service-profile-editor/ServiceProfileDialog.tsx`
  — add/edit modal.
- `apps/desktop/src/features/settings-form/SettingsForm.tsx` — global switch
  and renamed default labels.
- `apps/desktop/src-tauri/src/storage/defaults.json` — new default `1`.

Implementation notes:

- Rich entry shape:
  `{ url, deepProbe, customBytes, bodyBytes?, customSuccessCodes, successCodes? }`.
- Legacy `["https://a"]` decodes to `{ url: "https://a", deepProbe: true,
  customBytes: false, customSuccessCodes: false }`.
- `customBytes: true` requires `bodyBytes`; clamp `0..=1048576` on write and
  again at probe time.
- `customSuccessCodes: true` + empty `successCodes` means any 2xx for that URL.
- `customSuccessCodes: false` inherits global `serviceSuccessStatusCodes`.
- `global.serviceDeepProbeEnabled = false` forces `body_bytes = 0` for every
  URL.
- Service aggregate result uses the existing first-failure rule; no URL in
  `failure_code`, `message`, events, or logs.
- Reuse `SubscriptionDialog` patterns: remount dialog on open, block repeated
  save clicks, generic notices, returned row authoritative.

Reuse existing code:

- `Dialog` wrapper from `apps/desktop/src/components/ui/dialog.tsx`.
- `parse_status_codes` in `probe/service_check.rs`.
- Existing clamp constants and failure codes in `settings.rs` /
  `service_check.rs`.
- Existing `service_profile_create` / `service_profile_update` /
  `service_profile_remove` command names.

## Acceptance Criteria

- [ ] Service profile list renders separate cards with name, URL count,
      Enable switch, Edit and Delete actions.
- [ ] Add and Edit open one `ServiceProfileDialog`; Edit prefills name and all
      URL rows including custom flags/values.
- [ ] Dialog validates non-empty name and at least one URL before invoking.
- [ ] Editing name/URLs uses `service_profile_update`; omitted `isEnabled`
      and `isDefault` are preserved.
- [ ] Each URL row has `Deep probe`, `Custom bytes`, bytes input, `Custom
      success codes`, codes input, and remove control.
- [ ] New URL rows default to `deepProbe: true`, both custom switches off.
- [ ] Legacy flat `test_urls` JSON still loads and is rendered as default rich
      entries.
- [ ] Settings show `Deep probe enabled`, `Default service body bytes`, and
      `Default successful HTTP status codes`.
- [ ] Global `serviceDeepProbeEnabled` defaults to `true`, persists, clamps
      not needed, rolls back on failed toggle.
- [ ] `user_version` 7 → 8 migration adds
      `service_probe_deep_enabled INTEGER NOT NULL DEFAULT 1`.
- [ ] Probe precedence: global off forces status-only; per-URL custom bytes
      and custom codes override global when enabled; custom off inherits
      global.
- [ ] Custom bytes `0` disables body read for that URL only.
- [ ] Custom success codes use existing parser; empty string means any 2xx;
      invalid tokens dropped.
- [ ] Real-delay `generate_204` probe unaffected.
- [ ] No new command names, no per-URL result fields, no URL/body/native error
      text in events, SQLite detail columns, dialog, or logs.
- [ ] `pnpm test` and
      `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1`
      pass with required `TAURI_CONFIG` override where applicable.

## Validation

Automated:

- `pnpm test`
- `pnpm vitest run apps/desktop/src/features/service-profile-editor`
  (or Nx/Vitest project equivalent)
- `pnpm vitest run apps/desktop/src/features/settings-form`
- `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1`
- `pnpm --filter @mglaroute/contracts test` if Nx target exists; otherwise
  covered by `pnpm test`.

Manual:

- Add a service profile with two URLs in the new modal.
- Edit its name and one URL; verify reopened dialog shows saved values.
- Enable custom bytes on one URL with `0`; verify that URL passes on status
  only while the other still deep-probes.
- Set custom codes `200,204` on one URL; verify other 2xx fails only for that
  URL when its custom switch is on and it has no matching status.
- Toggle global `Deep probe enabled` off; verify all service URLs pass/fail by
  status only.
- Verify no raw URL or native error appears in notices, dialog, events, or log
  file.

## Risks And Dependencies

- JSON shape change is read-compatible but a new client DB cannot be safely
  downgraded to an older client.
- Existing seeded profiles remain flat JSON until edited.
- More per-URL body reads increase probe traffic, bounded by
  `test_concurrency` and `test_timeout_ms`.
- Custom codes accepting 3xx depend on existing reqwest redirect policy; final
  status counts.
- No per-URL result detail means an operator can see a service failed but not
  which URL failed.
- Existing stale docs/backlog statuses should be updated after implementation
  to avoid conflicting truth.

## Open Questions

None that block implementation.

## GitHub Issue Body

```markdown
## Summary

Make service profiles editable like subscriptions and allow per-URL deep-probe
configuration with global defaults.

## User outcome

- Add/edit service profiles from one modal.
- Edit profile name and URL list.
- Per URL: enable/disable deep-probe, custom bytes, custom HTTP success codes.
- Global settings become defaults; global switch can disable deep-probe.

## Scope

- Rich `test_urls` JSON entries, legacy flat strings still readable.
- `serviceDeepProbeEnabled` setting, default true, migration 7 → 8.
- Existing command names preserved.
- Aggregate service results unchanged.

## Acceptance criteria

- [ ] Cards + Add/Edit dialog for service profiles.
- [ ] Edit prefills name and per-URL settings.
- [ ] Per-URL deepProbe/customBytes/customSuccessCodes controls work.
- [ ] Global deep-probe switch and default labels work.
- [ ] Probe resolution: global off wins; per-URL custom overrides global.
- [ ] Legacy JSON loads.
- [ ] No URL/body/native error text in logs, events, or DB detail.
- [ ] JS and Rust tests pass.

## Docs

Approved design: `docs/superpowers/specs/2026-12-10-pretty-service-profiles-design.md`.
Ready spec: `docs/backlog/2026-12-10-pretty-service-profiles-ready-spec.md`.
```
