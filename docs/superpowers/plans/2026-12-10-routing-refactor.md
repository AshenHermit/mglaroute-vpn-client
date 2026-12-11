# Routing refactor — implementation plan

Spec: `docs/backlog/2026-12-10-routing-refactor-ready-spec.md`
Branch: `feat/routing-refactor` (already checked out from clean `main`).

Conventions: TDD at every step. Commit after each task group when green.
Keep command count at 35; route names stay stable. No raw errors in notices.
Use `invoke` typed surface and shared local wrappers (`Dialog`, `Switch`,
`Card`, `Button`, `Input`, `Textarea`, `Select`).

## File structure

Create:

- `apps/desktop/src/components/ui/carousel.tsx` — local shadcn-style parts
  around `useEmblaCarousel` from `@animate-ui/react/primitives/carousel`.
- `apps/desktop/src/features/routing-editor/RoutingProfileDialog.tsx` — one
  Add/Edit modal: name, rule list, selected-rule editor, mobile Carousel.

Modify:

- `packages/contracts/src/schemas.ts` — remove `enabled` from
  `RoutingProfileSchema`; keep `RoutingRuleSchema.enabled`.
- `packages/contracts/src/commands.ts` — `RoutingProfileUpdateArgsSchema`
  becomes `{ id, name }`.
- `packages/contracts/src/schemas.test.ts`,
  `packages/contracts/src/commands.test.ts`, any TS tests with `enabled` on
  routing profile fixtures.
- `apps/desktop/src-tauri/src/storage/models.rs` — `RoutingProfile` loses
  `enabled`; `RoutingProfilePayload` conversion updated.
- `apps/desktop/src-tauri/src/storage/routing_repo.rs` — `profile_from_row`,
  `insert_profile`, `update_profile`, `get_active_profile`, tests.
- `apps/desktop/src-tauri/src/commands/routing.rs` — `profile_create_impl`,
  `profile_update_impl`, `RoutingProfilePayload`, command signature.
- `apps/desktop/src-tauri/src/storage/schema.sql` — drop `enabled` from
  `routing_profiles`, index `(is_active)`, `user_version = 9`.
- `apps/desktop/src-tauri/src/storage/mod.rs` — v8→v9 migration; update all
  tests asserting `user_version == 8` to `9`.
- `apps/desktop/src-tauri/src/storage/routing_repo.rs` tests,
  `apps/desktop/src-tauri/src/commands/routing.rs` tests — single-active
  invariant, no `enabled` in payload.
- `apps/desktop/src/features/routing-editor/RoutingEditor.tsx` — replace
  inline table with vertical card list and dialog host.
- `apps/desktop/src/features/routing-editor/routing-editor.test.tsx` —
  rewrite for new UI.
- `apps/desktop/package.json` / lockfile — add `embla-carousel-react`
  (required by Animate UI Carousel).
- `AGENTS.md` — update Routing behavior and schema version at end.

## Task 1 — Contract: remove profile `enabled` (TS first)

Files: `packages/contracts/src/schemas.ts`, `packages/contracts/src/commands.ts`,
`packages/contracts/src/schemas.test.ts`, `packages/contracts/src/commands.test.ts`,
fixtures in `apps/desktop/src/**/*.test.tsx` that construct routing profiles.

Steps:

1. Add/adjust failing tests:
   - `RoutingProfileSchema.safeParse` succeeds without `enabled`, fails no
     differently with extra `enabled` only if strict mode expects rejection;
     follow existing schema strictness.
   - `CommandArgs` for `routing_profile_update` accepts `{id, name}` and no
     longer requires `enabled`.
2. Remove `enabled: z.boolean()` from `RoutingProfileSchema`.
3. Change `RoutingProfileUpdateArgsSchema` to `{ id: z.string(), name: z.string() }`.
4. Remove `enabled` from all routing profile fixtures; keep rule `enabled`.
5. Run `pnpm test` (must be green), commit `test(contracts): remove routing profile enabled`.

## Task 2 — SQLite schema + v8→v9 migration

Files: `apps/desktop/src-tauri/src/storage/schema.sql`,
`apps/desktop/src-tauri/src/storage/mod.rs`, tests in `storage/mod.rs`.

Steps:

1. Add failing migration test in `storage/mod.rs`:
   - open temp DB at v8 using current schema from `schema.sql` (or explicit
     table creation matching v8), insert profile with `enabled = 1`,
     `is_active = 1`, insert rule referencing it.
   - call `migrate(&conn)`.
   - assert `user_version == 9`; assert `PRAGMA table_info(routing_profiles)`
     has no `enabled`; assert profile name/`is_active`, rule and `sort`
     survived.
2. Update existing `assert_eq!(version, 8)` in migration tests to `9`.
3. Change schema: `PRAGMA user_version = 9;`; remove `enabled` column;
   change index to `(is_active)`.
4. Implement v8→v9 migration in `migrate()` after current v8 blocks:
   - detect `enabled` column on `routing_profiles` via `PRAGMA table_info`.
   - rebuild table in one transaction:
     `CREATE TABLE routing_profiles_new (...)` without `enabled`;
     `INSERT INTO routing_profiles_new SELECT id,name,is_active,sort,created_at,updated_at FROM routing_profiles`;
     `DROP TABLE routing_profiles`;
     `ALTER TABLE routing_profiles_new RENAME TO routing_profiles`;
     recreate indexes from `schema.sql` (running `include_str!("schema.sql")`
     after migration already does `CREATE INDEX IF NOT EXISTS`, so indexes
     are restored automatically).
   - preserve all columns; do not auto-activate any profile.
   - `PRAGMA user_version = 9;`.
   - Keep migration idempotent for fresh DBs (no `enabled` ⇒ skip rebuild).
5. Run cargo test (command below), commit `db: drop routing profile enabled`.

## Task 3 — Rust repo + command payload

Files: `apps/desktop/src-tauri/src/storage/models.rs`,
`apps/desktop/src-tauri/src/storage/routing_repo.rs`,
`apps/desktop/src-tauri/src/commands/routing.rs`, Rust tests in those files.

Steps:

1. Update/add failing tests:
   - `routing_repo::insert_profile` + `update_profile(&conn, id, name)` round
     trip without `enabled`.
   - `activate_profile(id)` leaves exactly one `is_active = 1`; second
     activation moves the flag; deactivation leaves zero.
   - `get_active_profile` no longer depends on `enabled`.
   - command payload test: `RoutingProfilePayload` has no `enabled`.
2. `models.rs`: remove `enabled` from `RoutingProfile`; remove it from
   `From<RoutingProfile> for RoutingProfilePayload` if payload defined here.
3. `routing_repo.rs`: remove `enabled` from `profile_from_row`, `insert_profile`,
   `update_profile`; change signature `update_profile(conn, id, name)`;
   `get_active_profile` query to `WHERE is_active = 1 ORDER BY sort, id LIMIT 1`.
4. `commands/routing.rs`: `profile_create_impl` builds model without `enabled`;
   `profile_update_impl(state, id, name)`; `routing_profile_update` command
   signature drops `enabled`; `routing_profile_activate` unchanged.
5. Check `commands/mod.rs` and `lib.rs` registration unchanged (names stable),
   update any test payload shape only.
6. Run cargo test, commit `rust: single routing activation flag`.

## Task 4 — Carousel primitive

Files: `apps/desktop/package.json`, pnpm lockfile,
`apps/desktop/src/components/ui/carousel.tsx`, optional test for component.

Steps:

1. Install `embla-carousel-react` in `apps/desktop` with pnpm (keep workspace
   lockfile updated). `@animate-ui/react` and `motion` already present.
2. Add `carousel.tsx` with local parts matching shadcn API:
   `Carousel`, `CarouselContent`, `CarouselItem`, `CarouselPrevious`,
   `CarouselNext`, using `useEmblaCarousel` from
   `@animate-ui/react/primitives/carousel` (do NOT import
   `embla-carousel-react` directly in app code).
   - `Carousel` accepts `opts` with `scale`/`visible` plus Embla options,
     `apiRef` callback for `scrollTo`, and children.
   - `CarouselContent` is the Embla viewport container; `CarouselItem` is a
     slide; `CarouselPrevious`/`CarouselNext` are buttons wired through Embla
     context.
   - Keep accessible labels and keyboard support; avoid horizontal page scroll.
   - Optionally use `CarouselDots`/`CarouselCounter` from Animate UI for
     current-rule indication.
3. Verify `pnpm --filter @mglaroute/desktop build` and `pnpm test` green.
4. Commit `ui: add animated carousel primitive`.

## Task 5 — Routing UI: cards + one modal

Files: `apps/desktop/src/features/routing-editor/RoutingEditor.tsx`, new
`RoutingProfileDialog.tsx`, rewrite `routing-editor.test.tsx`.

Steps:

1. Write failing tests first:
   - profile cards render one switch; clicking it calls
     `routing_profile_activate` with `{id}`.
   - no `Activate` button; no inline rule table.
   - Add opens `RoutingProfileDialog` with empty draft; Save creates profile
     then rules.
   - Edit opens same dialog prefilled; rule switch calls
     `routing_rule_update` with flipped `enabled`; selected rule appears in
     right panel.
   - mobile/narrow test: Carousel renders one button per rule; clicking a
     button selects the rule in the editor; current rule visibly indicated.
2. `RoutingEditor.tsx`:
   - load profiles via `routing_profile_list`; load rules only for selected
     profile via `routing_rule_list`.
   - render vertical stack of `Card`s (pattern from `ServiceProfileEditor`):
     name, `Switch checked={profile.isActive}`, Edit button, Delete button.
   - switch handler calls `invoke("routing_profile_activate", { id })` only
     (never `routing_profile_update` with `enabled`); re-fetch profiles after
     success; safe notice on failure.
   - `Add profile` opens dialog with `mode="add"`, `profile=null`,
     `rules=[]`; Edit opens with current rules.
3. `RoutingProfileDialog.tsx`:
   - `Dialog` with `contentClassName` overriding default: wide on desktop
     (`sm:max-w-5xl`), `flex flex-col` stacked on narrow.
   - Local draft state: `{ name, rules: RoutingRuleDraft[] }`, `selectedRuleId`.
   - Desktop (`sm:` and up): grid with narrow left panel (list of rules with
     remark, outbound badge, domain/IP count, `Switch` for `enabled`) and
     larger right panel with fields: remark (`Input`), outbound (`Select`:
     `proxy|direct|block`), domains/IPs (`Textarea`, split by newline) and
     Add/Remove/Up/Down controls.
   - Narrow: modal vertical; left panel replaced by horizontal `Carousel`
     of rule-name buttons; selecting a button sets `selectedRuleId` and
     scrolls carousel to that index; show `CarouselDots`/counter or an
     `aria-current` style selected state.
   - Rule `enabled` switch: on click, call existing `routing_rule_update`
     for saved rules (with current fields + flipped `enabled`) when editing;
     for unsaved drafts flip local state only. On failure keep old state and
     `useAppStore.setNotice("Could not update routing rule", "error")`.
   - Save: validate name non-empty and at least one rule? Existing editor
     allowed empty list; keep allowed empty list unless operator says otherwise.
     For add: `routing_profile_create({name})`, then create rules in order.
     For edit: `routing_profile_update({id,name})`, then reconcile rule
     drafts via existing `routing_rule_create/update/remove/reorder`.
     Simplest deterministic approach: update name, then for each draft rule
     call create or update, then remove rules absent from draft, then apply
     reorder by comparing sorted drafts. Do not delete/recreate on every Save.
     On any failure show fixed notice and keep dialog open.
   - Do not claim success before all invokes resolve. Close dialog only after
     success and re-fetch from `RoutingEditor`.
4. Run `pnpm test`, `pnpm --filter @mglaroute/desktop build`, cargo test.
   Commit `ui(routing): card list and profile dialog`.

## Task 6 — Docs and full verification

Files: `AGENTS.md`, spec verdict if needed.

Steps:

1. Update `AGENTS.md` Routing item: single `isActive`, no profile `enabled`,
   card list + modal UI, schema version 9, Carousel on mobile.
2. Run full verification:
   - `pnpm test`
   - `NX_DAEMON=false pnpm build`
   - `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1`
   - Manual narrow-window pass from the spec (create/edit, switch profiles,
     switch rules, Carousel swipe, config generation).
3. Commit docs + verification fixes: `docs: routing refactor behavior`.

## Validation commands (copy-paste)

PowerShell:

```powershell
pnpm test
NX_DAEMON='false' pnpm build
pnpm --filter @mglaroute/desktop build
$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1
```

GitHub Actions `test-js`, `test-rust`, `smoke-release` on Windows + Ubuntu
remain authoritative. Local `cargo test` needs test-only `TAURI_CONFIG` and
`-- --test-threads=1` because `EVENT_SINK` is process-global.

## Risks / checkpoints

- Keep rule `enabled`; only profile `enabled` is removed.
- Migration must not orphan `routing_rules`; test with existing rule row.
- `routing_profile_activate` already clears all flags in one transaction —
  do not reimplement with two writes.
- `command_list!` names unchanged; contract args/payload change must stay in
  sync with Rust.
- Animate UI Carousel docs: `npm install @animate-ui/react motion`, shadcn
  `carousel`, then `animate-ui animate carousel`; local wrapper avoids CLI
  rewrite and uses installed `useEmblaCarousel` plus `embla-carousel-react`.
- Narrow rule switches: if not embedded in Carousel buttons, render a
  compact switch beside each button so mobile can toggle rules.
