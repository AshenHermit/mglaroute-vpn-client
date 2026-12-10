# Pretty Service Profiles — design

Status: accepted

## Intent

Service profiles are currently create-only: the Settings tab accepts a name and
a newline-separated URL list, then rows expose only enable and delete. Service
checks apply one global body-byte budget and one global HTTP success-code list
to every URL. Operator wants the same add/edit clarity as subscriptions and
per-URL overrides without losing current global defaults.

## Chosen approaches

Approaches were laid out and the operator chose:

1. Store per-URL settings inside `test_urls` JSON as rich entries, not a new
   SQLite table.
2. Use one `ServiceProfileDialog` for add/edit, with profile cards in the list,
   mirroring `SubscriptionDialog` / `SubscriptionList`.
3. Per-URL values override global defaults.
4. Add a global `serviceDeepProbeEnabled` flag, default `true`.
5. `deepProbe` is a plain boolean, default `true` for every URL.
6. Per-URL custom success codes: switch on + empty list explicitly means any
   2xx; switch off inherits the global list.
7. Keep per-service aggregate results; no per-URL result rows, events, or
   dialog details.

## Goals / non-goals

Goals:

- One modal for Add and Edit service profiles.
- Edit profile name and full URL list, including per-URL probe settings.
- Separate profile cards instead of the current inline create form plus plain
  `<ul>` rows.
- Global probing settings stay as defaults:
  - `serviceDeepProbeEnabled` — new, default `true`.
  - `serviceProbeBodyBytes` — existing, default `32768`, clamp `0..=1048576`.
  - `serviceSuccessStatusCodes` — existing, default `""`, any 2xx.
- Per-URL overrides:
  - `deepProbe: boolean` — default `true`.
  - `customBytes: boolean` plus `bodyBytes?: number` — custom bytes applies
    only when flag on; value clamped like global.
  - `customSuccessCodes: boolean` plus `successCodes?: string` — custom codes
    applies only when flag on; same parser as global; empty means any 2xx.
- Backward-compatible decode of existing `test_urls` flat `string[]`.
- Existing domain rules stay: explicit proxy only, one timeout budget, safe
  failure codes, no URL/body/raw error logging.

Non-goals:

- No new SQLite table and no `user_version` bump.
- No new Tauri command names or event shapes.
- No per-URL result granularity; `profile_service_results` stays aggregate per
  service profile.
- No change to real-delay `generate_204` probe.
- No anti-DPI, routing, connection, or subscription behavior changes.
- No per-service-profile (whole-profile) overrides; only per-URL.
- No client-side raw native error display.

## Data model

`service_profiles.test_urls` remains a `TEXT` JSON column. New canonical
element shape:

```ts
type ServiceTestUrl = {
  url: string;
  deepProbe: boolean;
  customBytes: boolean;
  bodyBytes?: number;
  customSuccessCodes: boolean;
  successCodes?: string;
};
```

Rust mirrors it with serde camelCase payloads and snake_case internal fields:

```rust
struct ServiceTestUrl {
    url: String,
    deep_probe: bool,
    custom_bytes: bool,
    body_bytes: Option<i64>,
    custom_success_codes: bool,
    success_codes: Option<String>,
}
```

Decode rules:

- Existing `["https://a", "https://b"]` becomes entries with `deepProbe: true`,
  `customBytes: false`, `customSuccessCodes: false`; no extra fields needed in
  stored JSON.
- Unknown fields ignored.
- Malformed entries or non-`https://` URLs make the payload invalid; commands
  return the existing `InvalidInput` code.
- Canonical write always serializes rich entries, including the booleans.
  Optional fields are omitted when their custom flag is off.

Resolution at probe time, per URL:

```text
deep_probe = global.serviceDeepProbeEnabled && entry.deepProbe
body_bytes = if global.serviceDeepProbeEnabled && entry.customBytes
             then clamp(entry.bodyBytes.unwrap_or(global default), 0..=1048576)
             else if global.serviceDeepProbeEnabled && entry.deepProbe
                  then clamp(global.serviceProbeBodyBytes, 0..=1048576)
                  else 0
codes = if entry.customSuccessCodes
        then parse_status_codes(entry.successCodes.unwrap_or_default()) // "" => any 2xx
        else parse_status_codes(global.serviceSuccessStatusCodes)      // "" => any 2xx
```

`body_bytes = 0` keeps the existing status-only behavior. A custom bytes value
of `0` explicitly disables body read for that URL even when global bytes are
positive. Global `serviceDeepProbeEnabled = false` forces `body_bytes = 0` for
every URL.

## Settings

Add to `SettingsSchema`, `SettingsPayload`, `SettingsUpdatePatch`,
`defaults.json`, Rust settings model/repo, and `SettingsForm`:

- TS: `serviceDeepProbeEnabled: boolean`
- Rust/SQLite: `service_probe_deep_enabled INTEGER NOT NULL DEFAULT 1`

Migration:

- `PRAGMA user_version` 7 → 8, additive column:
  `ALTER TABLE settings ADD COLUMN service_probe_deep_enabled INTEGER NOT NULL DEFAULT 1;`
- v1→v8 migration tests must assert the new default is `1`.

Settings UI labels:

- `Deep probe enabled` — switch; hint: `When off, service URLs are checked by HTTP status only`.
- `Default service body bytes` — rename existing label; hint unchanged plus `Per-URL custom bytes override this`.
- `Default successful HTTP status codes` — rename existing label; hint plus `Per-URL custom codes override this`.

No rename of the persisted keys `serviceProbeBodyBytes` /
`serviceSuccessStatusCodes`; only user-facing labels change.

## Contracts and commands

Keep command names unchanged:

- `service_profile_list` returns `ServiceProfile[]` with `testUrls: ServiceTestUrl[]`.
- `service_profile_create` args: `{ name: string; testUrls: ServiceTestUrl[] }`.
- `service_profile_update` args: `{ id; name?; testUrls?; isEnabled?; isDefault? }`.
- `service_profile_remove` unchanged.

`packages/contracts/src/commands.ts` must use the shared `ServiceTestUrlSchema`
instead of `z.array(z.string())`. `packages/contracts/src/schemas.ts` owns the
schema and exported `ServiceTestUrl` type. Rust command payloads use a
`Vec<ServiceTestUrlPayload>` with camelCase serde rename.

Validation:

- Name trimmed non-empty.
- At least one URL.
- Every `url` must be HTTPS and parseable by `reqwest::Url`, matching current
  `validate_test_urls`.
- `bodyBytes` required when `customBytes` is true or reject `InvalidInput`;
  required when custom flag off? No — omit it.
- `successCodes` optional; empty string is valid when `customSuccessCodes` is
  true.
- Duplicate profile names rejected as today.
- Duplicate URLs allowed as today.
- Backend clamps byte values on write and again at probe time.

## UI

`ServiceProfileEditor.tsx` becomes a list of cards plus an `Add profile`
button, following `SubscriptionList.tsx`:

- Cards show name, URL count, `Enable` switch, `Edit`, `Delete`.
- Delete keeps current behavior (no confirmation dialog) unless later requested.
- Dialog state: `{ mode: "add" | "edit"; profile: ServiceProfile | null }`.
- Reopen/close clears local state by remounting the dialog.
- `ServiceProfileDialog.tsx` owns one form:
  - `Name` input.
  - URL rows with: URL input, `Deep probe` switch, `Custom bytes` switch,
    bytes number input when on, `Custom codes` switch, codes input when on,
    `Remove` button.
  - `Add URL` button appends a default row (`deepProbe: true`, both custom
    switches off).
  - `Cancel` / `Add profile` or `Save changes`.
  - Saving disabled while a save is in flight; repeated clicks ignored.

Fixed notices remain generic: `Could not add service profile`,
`Could not update service profile`, `Could not remove service profile`, and
`Could not load service profiles`. Local inline errors: `Enter a profile name.`,
`Add at least one test URL.`

`isDefault` stays backend/seed metadata; no UI control in this pass.

## Probe behavior

`probe_http_phase` decodes each service profile's `test_urls` into
`Vec<ServiceTestUrl>` with legacy fallback. For each entry it resolves the
effective body bytes and codes as above and calls a per-URL-aware
`check_service_profile`. The existing per-service aggregate result is kept:

- `reachable = all URL outcomes reachable`.
- `latency_ms` uses the existing aggregation rule.
- `failure_code` / `message` use the first failing outcome, preserving fixed
  codes such as `http_status` and `body_too_short`.
- No URL is included in any result, event, or log line.

`parse_status_codes` stays the single parser. Explicit codes only; no ranges;
final status after reqwest redirect policy counts. Real-delay probe unaffected.

## Tests

Frontend:

- `ServiceProfileDialog`: add with one URL; edit prefills name and URL rows;
  custom bytes/codes controls appear only when their switches are on; add URL /
  remove URL; validation; repeated save ignored; generic error notices.
- `ServiceProfileEditor`: card list, add/edit dialog wiring, enable toggle
  patches only `isEnabled`, delete removes card.
- `SettingsForm`: new global deep-probe switch persists and rolls back on
  failure; renamed default labels render.
- Contracts: `ServiceProfileSchema` and command args accept rich entries and
  reject malformed entries.

Rust:

- Legacy flat JSON decodes to default rich entries.
- Rich JSON round-trips through repo and commands.
- Invalid HTTPS/name/bodyBytes payloads return `InvalidInput`.
- Per-URL precedence: custom bytes/codes win; custom off inherits global;
  global deep-probe off forces body bytes 0; custom empty codes means any 2xx;
  `body_too_short` still fails; timeout and body read share one budget.
- `user_version` 7→8 migration sets `service_probe_deep_enabled = 1`.

## Risks / notes

- `test_urls` JSON shape change is backward-compatible on read but old clients
  cannot read new databases; no rolling-downgrade support is promised.
- More per-URL body reads can raise traffic; total remains bounded by
  `test_concurrency` and `test_timeout_ms`.
- Custom codes with `3xx` still mean final status after redirects; reqwest
  redirect policy is unchanged.
- Existing seeded profiles keep flat JSON until edited; this is intentional.
- No per-URL failure detail means the dialog cannot say which URL failed; that
  is an explicit scope decision.

## Open questions

None that block implementation.
