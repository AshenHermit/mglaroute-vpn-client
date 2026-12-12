# Server probe details in server dialog — design

Status: accepted

## Goal

Server details dialog (opened by chevron in the server row) must show detailed
availability: delay, every enabled service profile with per-service latency,
pass/fail state, and a safe failure code plus short human-readable reason for
failed checks. No in-dialog retest button: the existing Run test / auto-test
cycles refresh data.

## Current state

- `Profile` payload carries only `latencyMs`, `reachable`, `checkedAt`.
- `ProbeServiceResult` carries `serviceProfileId` and boolean `reachable`.
- `profile_service_results` stores only `reachable` and `checked_at`.
- `ServerDetailsDialog` shows generic profile facts only.

## Chosen approach

Full metrics with safe failure reasons. No raw URLs, tokens, bodies or native
error strings reach UI or logs.

### Data model

Extend `profile_service_results` via migration `user_version = 5 -> 6`:

- `latency_ms INTEGER` nullable; duration of that service check in ms.
- `failure_code TEXT` nullable; stable safe code.
- `message TEXT` nullable; short safe text.

Legacy rows keep `NULL` values and render as legacy fail/pass without fake
latency. Fresh failed samples overwrite these fields; fresh passing samples set
`failure_code = NULL`, `message = NULL`.

Safe failure codes:

- `empty_urls` — profile has no test URLs.
- `proxy_config` / `client_config` — local proxy/HTTP client construction failed.
- `request_failed` — transport error, no HTTP response.
- `http_status` — non-2xx response.
- `body_too_short` — deep-probe body budget not delivered.
- `timeout` — check exceeded `testTimeoutMs`.
- `core_error` — temporary probe core failed before HTTP checks.
- `cancelled` — run stopped before result.
- `not_tested` — no persisted result for an enabled service.

Messages are fixed strings in the Rust payload, e.g. `No test URLs configured`,
`HTTP status was not 2xx`, `Response body was too short`. No interpolation of
URL or backend text.

### Contracts

Rust `ProfilePayload` gains `serviceResults: Vec<ProfileServiceResultPayload>`
with fields `serviceProfileId`, `name`, `reachable`, `latencyMs`, `failureCode`,
`message`, `checkedAt`. `profile_list` fills it from enabled service profiles
plus persisted results; missing result uses `not_tested`.

TS `ProfileSchema.serviceResults` is optional for backward-compatible fixtures;
native command always emits it. `ProbeServiceResultSchema` for live events
gains optional detail fields so live patching never drops them. No new command.

### Backend probe

`check_service_profile` returns a safe outcome (`reachable`, `latencyMs`,
`failureCode`, `message`) instead of a bare bool; it measures elapsed time for
the whole service check and maps each failure path to a safe code. Network
failures are not retried; infrastructure retries stay unchanged. `ProbeSample`,
`ProbeServerEvent` and `persist_probe_samples` carry the extended fields so a
fresh sample updates storage and UI consistently.

### Frontend

`ServerDetailsDialog` keeps existing facts and adds an `Availability` section:

- overall state: `ok` only when every service result is reachable, `failed`
  otherwise, `not tested yet` when there are no service results and no
  `checkedAt`; plus delay and last checked time;
- one row per enabled service: name, latency (`—` if absent), state and reason
  text for failures;
- `Service results are from the last completed test` note.

Rows come from `profile.serviceResults ?? []`. Existing modal actions unchanged.
No favorite/select behavior changes. Session-only; no new Zustand state.

Current-scope terminal `probe-server` events trigger `refreshProfileDetails(profileId)`; the merge only updates `checkedAt`/`serviceResults` for rows whose patch sequence is unchanged, otherwise keeps the event-patched row. `Servers.tsx` resolves the open dialog profile live from the store by id; when the id is absent, the dialog is hidden/cleared.

## Tests

- Rust: service check outcome codes; persistence of latency/code/message;
  migration v5 -> v6; `profile_list` payload includes enabled services.
- TS: schema accepts extended `Profile`; dialog renders per-service latency and
  failure reason, and omits invented values for missing data.
- Existing probe/reconnect behavior must stay green: busy codes, cancellation,
  instant failover, sorting, auto-reconnect.

## Out of scope

- No retest button in the dialog.
- No storage of URLs, request/response bodies or raw native errors.
- No new command surface or persisted UI settings.
