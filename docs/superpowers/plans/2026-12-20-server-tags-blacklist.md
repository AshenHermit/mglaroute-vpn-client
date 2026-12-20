# Server tags and blacklist — implementation plan

Spec: `docs/backlog/2026-12-20-server-tags-blacklist-ready-spec.md`
Branch: `feature/server-tags-blacklist` (already checked out).
Conventions: TDD before implementation, commit after each task group when green.
No raw errors in notices. Keep command registry in sync (35 → 40 names).
Blacklist state and tags live in SQLite; filter state stays in persisted UI store.

## File structure

Create:

- `apps/desktop/src-tauri/src/commands/server_tags.rs` — typed command surface
  for tag and blacklist mutations. Calls repo helpers, manages mutation permit,
  handles connected-server switch/disconnect through existing connection paths.
- `apps/desktop/src/features/server-list/server-tags-dialog.test.tsx` — UI test
  for tag editor/blacklist controls inside `ServerDetailsDialog`.
- `apps/desktop/src/features/server-list/server-filter.test.ts` — pure filter
  tests for `tag` and `blacklisted`.

Modify:

- `packages/contracts/src/schemas.ts` — add `ServerTagSchema`, add `tags:
  string[]` and `blacklisted: boolean` to `ProfileSchema`.
- `packages/contracts/src/commands.ts` — add five commands:
  `server_tag_add`, `server_tag_remove`, `server_tags_set`,
  `server_blacklist_set`, `server_tags_list`.
- `packages/contracts/src/commands.test.ts` — expected command list 35 → 40.
- `apps/desktop/src-tauri/src/lib.rs` — add five Tauri commands to
  `command_list!`.
- `apps/desktop/src-tauri/src/commands/mod.rs` — `pub mod server_tags;` and
  `pub use server_tags::{...}`.
- `apps/desktop/src-tauri/src/storage/schema.sql` — `PRAGMA user_version = 11`,
  add `blacklisted` column and `profile_tags` table + indexes.
- `apps/desktop/src-tauri/src/storage/mod.rs` — v10→v11 additive migration,
  update existing `assert_eq!(version, 10)` tests to `11`, add migration test.
- `apps/desktop/src-tauri/src/storage/models.rs` — add `blacklisted: bool` and
  `tags: Vec<String>` to `Profile` + `Default`.
- `apps/desktop/src-tauri/src/storage/repos.rs` — `profile_from_row` loads
  `blacklisted`/`tags`; `upsert_many` preserves blacklist/tags on conflict;
  add helpers `set_blacklisted`, `list_blacklisted`, `add_tag`, `remove_tag`,
  `set_tags`, `all_tags`; add `include_blacklisted` filter helpers or make
  `list_present*` skip blacklisted by default.
- `apps/desktop/src-tauri/src/commands/probe.rs` — `ProfilePayload` gains
  `tags`/`blacklisted`; `From<Profile>` maps them.
- `apps/desktop/src-tauri/src/commands/connection.rs` — explicit blacklisted
  connect returns no profile; `select_connect_profile` relies on blacklist-aware
  repo queries.
- `apps/desktop/src-tauri/src/commands/mod.rs` — connected-server blacklist
  call path uses existing permits and `connect_impl`/`disconnect_impl`.
- `apps/desktop/src-tauri/src/subscription/import.rs` — no logic change needed
  beyond repo `upsert_many` preservation; update tests for new Profile fields.
- `apps/desktop/src/stores/ui.store.ts` — `ServerFilter.kind` adds `tag` and
  `blacklisted`, `tag?: string`; keep persisted.
- `apps/desktop/src/features/server-list/server-filter.ts` — exclude
  blacklisted from all normal filters, implement `tag` and `blacklisted` cases.
- `apps/desktop/src/app-shell/ServerRail.tsx` — tag chips from
  `server_tags_list` plus Blacklisted button; active state uses `filter`.
- `apps/desktop/src/features/server-table/ServerTable.tsx` — render tag chips
  in row; keep favorite and selection behavior unchanged.
- `apps/desktop/src/features/server-list/ServerDetailsDialog.tsx` — add tag
  editor and blacklist toggle; call commands and refresh `profile_list`.
- `apps/desktop/src/pages/Servers.tsx` — wire details dialog mutations and rail
  tag list; re-fetch profiles after changes.
- `apps/desktop/src/app-shell/AppShell.tsx` (or whichever root owns rail) —
  ensure `server_tags_list` is loaded when profiles change.
- `apps/desktop/AGENTS.md` and root `AGENTS.md` — record new behavior only if
  project convention requires status/doc sync.

## Task 1 — Contracts first (TDD)

Files: `packages/contracts/src/schemas.ts`, `commands.ts`, `commands.test.ts`.

1. Add failing tests:
   - `ProfileSchema.safeParse` succeeds with `tags: []` and
     `blacklisted: false`; fails when either field is missing.
   - `EXPECTED_COMMAND_NAMES` includes all five new commands, count 40.
   - New command arg schemas accept: `{ id, tag }`, `{ id, tags }`, `{ id,
     blacklisted }`, empty args for tag list.
2. Implement schemas:
   - `export const ServerTagSchema = z.string().min(1).max(64);`
   - `ProfileSchema` adds `tags: z.array(ServerTagSchema)` and
     `blacklisted: z.boolean()`.
   - `ServerTagArgsSchema = z.object({ id: z.string(), tag: ServerTagSchema })`
   - `ServerTagsSetArgsSchema = z.object({ id: z.string(), tags:
     z.array(ServerTagSchema).max(20) })`
   - `ServerBlacklistSetArgsSchema = z.object({ id: z.string(), blacklisted:
     z.boolean() })`
   - `COMMANDS` entries return `ProfileSchema` for mutations and
     `z.array(ServerTagSchema)` for `server_tags_list`.
3. Run `pnpm --filter @mglaroute/contracts test` or full `pnpm test` from
   workspace root; commit `feat(contracts): server tags and blacklist commands`.

## Task 2 — SQLite schema, migration, model and repo (TDD)

Files: `storage/schema.sql`, `storage/mod.rs`, `storage/models.rs`,
`storage/repos.rs`.

1. Add failing Rust tests:
   - Migration from a v10 DB adds `profiles.blacklisted` default 0, creates
     `profile_tags` and indexes, ends at `user_version = 11`, and leaves
     existing rows untouched.
   - `upsert_many` with a profile id/subscription/server that already exists
     does not clear `blacklisted = 1` or its tags.
   - `add_tag`, `remove_tag`, `set_tags`, `set_blacklisted`, `all_tags`,
     `list_blacklisted` work; `list_present` and `list_present_enabled` exclude
     blacklisted rows.
   - `tags_for_profile` returns deterministic sorted tags.
2. Implement schema/migration:
   - `PRAGMA user_version = 11;` at top of `schema.sql`.
   - `profiles` adds `blacklisted INTEGER NOT NULL DEFAULT 0`.
   - Create `profile_tags (profile_id TEXT NOT NULL REFERENCES profiles(id) ON
     DELETE CASCADE, tag TEXT NOT NULL, PRIMARY KEY(profile_id, tag))` and
     `idx_profile_tags_tag(tag)`.
   - In `migrate`, before `include_str!(schema.sql)`, detect missing
     `blacklisted` column and missing `profile_tags` table, add them, set
     `PRAGMA user_version = 11`. Keep existing `PRAGMA user_version` sequence
     ending with 10, then 11. Update all version assertions from 10 to 11.
3. Implement models/repos:
   - `Profile` gains `blacklisted: bool`, `tags: Vec<String>`; Default false/empty.
   - `profile_from_row` reads `blacklisted` and joins tags via correlated
     subquery or post-load helper (prefer one SQL join in list queries; helper
     `load_tags_for(conn, id)` for single-row reads).
   - `upsert_many` conflict update must not touch `blacklisted` or tags.
   - `list_present`, `list_present_enabled` add `AND p.blacklisted = 0`.
   - New `list_blacklisted` uses `WHERE p.blacklisted = 1` with same join shape
     for UI Blacklisted view.
   - Tag helpers validate normalization in command layer, not repo: trimmed,
     non-empty, ≤64 chars, max 20 distinct. Repo stores exactly what command
     passes.
4. Run targeted cargo tests with test-only config; commit
   `feat(storage): durable server tags and blacklist`.

## Task 3 — Backend commands and hard exclusion (TDD)

Files: `commands/server_tags.rs`, `commands/mod.rs`, `lib.rs`,
`commands/connection.rs`, `commands/probe.rs`, plus Rust tests.

1. Add failing Rust tests:
   - `server_tags_add/remove/set` persist and return updated Profile payload.
   - `server_blacklist_set(id, true)` preserves tags/results, sets flag.
   - Blacklisted profile never appears in `profile_list` normal view helper
     (`build_profile_payloads` still returns it; filter is UI responsibility,
     but `list_present_enabled`/`candidates` must exclude it).
   - Explicit `connection_connect(Some(blacklisted_id))` returns not found and
     no state change.
   - `best_eligible_profile`, `candidates`,
     `best_persisted_missing_target`, `missing_server_target` skip blacklisted.
   - With connected blacklisted server: switch occurs to best eligible target;
     with none, `disconnect_impl` runs and desired-connected is cleared.
   - With connection permit busy: blacklist row commits, command returns
     `connection_busy`, live session remains unchanged.
   - Refetch/import keeps blacklist and tags for same (subscription, server).
2. Implement `ProfilePayload` fields + `From<Profile>` mapping.
3. Implement `server_tags.rs`:
   - `pub async fn server_tag_add(state: State<'_, AppState>, args:
     ServerTagArgs) -> Result<ProfilePayload, CommandError>` (and remove/set).
   - Use `state.mutation_permit()` / `state.try_mutation_permit()` following
     existing subscription command pattern; map DB errors to `storage`.
   - Normalize tags before write; reject empty/overlong or >20 with
     `invalid_input`; deduplicate.
   - `server_tags_list` uses `profile_repo::all_tags`, no permit needed for read.
   - `server_blacklist_set`:
     1. mutation permit; validate profile exists; no-op if flag already equals
        target.
     2. `profile_repo::set_blacklisted` in a small transaction.
     3. If unblacklist: return profile.
     4. If blacklisting and the id is connected: acquire connection permit via
        existing `connect_permit`/`connection_permit`. If busy, return
        `connection_busy` after flag committed.
     5. Clear manual pin if pinned id matches.
     6. Pick `best_eligible_profile`; if Some call `connect_impl(id)`, else
        `disconnect_impl`.
     7. Refresh payload from repo and return.
4. Update `commands/mod.rs` exports and `lib.rs` registration.
5. Update existing tests constructing `Profile` literals with new fields.
6. Run full `cargo test` with test-only config; commit
   `feat(commands): server tag and blacklist commands`.

## Task 4 — UI state, filters and rail (TDD)

Files: `ui.store.ts`, `server-filter.ts` + new test, `ServerRail.tsx`, tests.

1. Add failing frontend tests:
   - `filterProfiles` with `kind: "tag"` returns only profiles containing tag.
   - `filterProfiles` with `kind: "blacklisted"` returns only blacklisted.
   - All other filter kinds exclude blacklisted profiles.
   - Rail renders Blacklisted button and tag chips; clicking sets filter.
2. Implement:
   - `ServerFilter` adds `tag?: string`; kinds add `tag`, `blacklisted`.
   - `filterProfiles`: first drop blacklisted unless `kind === "blacklisted"`;
     exact tag match for `kind === "tag"`.
   - `ServerRail`: read `server_tags_list` into local state (fetch on mount and
     when profile list changes), render chip buttons below subscription filters,
     render Blacklisted filter button.
   - Update any navigation tests for new buttons.
3. Run targeted frontend tests (`pnpm --filter @mglaroute/desktop test` or
   full `pnpm test`); commit `feat(ui): server tag and blacklist filters`.

## Task 5 — Details dialog and row chips (TDD)

Files: `ServerDetailsDialog.tsx`, `ServerTable.tsx`, `Servers.tsx`,
`server-tags-dialog.test.tsx`, server table tests.

1. Add failing tests:
   - Dialog shows current tags and blacklist state.
   - Add tag invokes `server_tag_add` and refreshes profile; remove tag invokes
     `server_tag_remove`.
   - Blacklist toggle invokes `server_blacklist_set` and shows error notice on
     `connection_busy` without raw error text.
   - Row renders tags as chips and marks blacklisted state.
2. Implement:
   - Dialog props gain `onChanged?: () => void` (or use store refresh directly)
     and mutations call `invoke("server_tag_add" | ... )`; on success call
     `refreshProfileDetails`.
   - Tag input with Enter/button; chips with remove buttons; Blacklist/Unblacklist
     button. No raw error text: use `commandErrorCode`.
   - `ServerTable`: render `profile.tags` chips in the remarks cell; add a
     `Blacklisted` badge when `profile.blacklisted`.
   - `Servers.tsx`: pass through details props and keep `profile_list` refresh
     after mutations.
3. Run targeted tests; commit `feat(ui): edit server tags and blacklist`.

## Task 6 — Docs, full verification and cleanup

Files: root `AGENTS.md`, `docs/e2e-checklist.md`.

1. Add status paragraph for server tags/blacklist, including v11 schema and
   full exclusion semantics. Add manual checklist: tag persistence, blacklist
   exclusion from test/connect/reconnect, connected-server switch/disconnect,
   Blacklisted view, refetch preservation.
2. Remove any temporary tests or debug logging. Ensure no subscription URL,
   link, raw config, credentials or tag text in logs/errors.
3. Verification, exact commands:
   - `pnpm test`
   - `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1`
   - Optional compile gate: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo check --manifest-path apps/desktop/src-tauri/Cargo.toml`
4. `git status --short --branch`; final commit
   `docs: record server tags and blacklist pass` if docs changed.

## Notes / constraints

- Blacklisted profiles remain in `profile_list` so the dedicated Blacklisted
  view can render them. All *selection* helpers exclude them.
- No new safe error codes. `server_blacklist_set` may return existing
  `connection_busy`; explicit connect to blacklisted id returns `not_found`.
- Tag strings are user-authored free text. Treat as non-secret but never log
  them and never include them in error text.
- Manual pin is session-only: blacklisting a pinned server clears the pin.
- Avoid touching xray config generation: tags do not affect routing.
- Updater, tray and Android paths reuse connection/disconnect; no new teardown.
