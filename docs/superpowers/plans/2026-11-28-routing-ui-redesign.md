# Routing UI Redesign Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the routing settings UI with profile cards, collapsible rule panels, modals, and animated Radix primitives; remove the duplicate profile `enabled` flag.

**Architecture:** SQLite v2тЖТv3 migration drops `routing_profiles.enabled`; a new `routing_rules_replace` command atomically swaps a profile's rules; contracts and the `command_list!` surface change with it. Shared `Switch`/`Tabs` wrappers move to `@animate-ui/react` Radix primitives, `Collapsible` is added, and `RoutingEditor` is rebuilt as vertical cards with modals.

**Tech Stack:** Tauri v2 + Rust/rusqlite, React 19 + TypeScript strict, Tailwind 4, `@animate-ui/react@2.4.6` Radix primitives, `motion@14.14.0`, Zustand 5 (session-only UI state).

**Spec:** `docs/superpowers/specs/2026-11-28-routing-ui-redesign-design.md`

## Global Constraints

- Work only in worktree `D:\Users\hermit\vpn\mglaroute-vpn-client\.worktrees\routing-ui-redesign` on branch `feature/routing-ui-redesign`.
- Use `@animate-ui/react/primitives/radix-ui` (operator-corrected), **not** `base-ui`. Dependencies `@animate-ui/react` and `motion` already exist in `apps/desktop/package.json` and `pnpm-lock.yaml`; run `pnpm install --frozen-lockfile` before tests.
- Remove profile `enabled` everywhere: schema column, model field, repo parameter, payload field, Zod schema field, command argument, UI control. `routing_profile_update` stays for rename only: `{ id, name }`.
- `lib.rs::command_list!` registers every Tauri command and `commands/mod.rs::command_names_registered()` asserts the sorted command-name surface; keep both in sync.
- Rust emits `camelCase`; Zod contracts must match exactly. Rule `outbound` stays `proxy|direct|block`; rule `enabled` stays.
- SQLite `PRAGMA user_version` becomes 3; existing rows survive. No `PRAGMA foreign_keys` тАФ child rules are deleted explicitly in a transaction.
- `build_probe_config` and connection config generation must not change behavior; no routing logic changes beyond the removed profile flag.
- Caveman-mode terse output; exact identifiers preserved.

## Review Focus

- Removing `enabled` from a live v2 database must preserve profiles, active flags, rules, and all other settings тАФ pinned by `migrates_v2_routing_profiles_to_v3_without_data_loss` (Task 1).
- `routing_rules_replace` must be atomic: a validation failure on any rule leaves the old list intact тАФ pinned by `rules_replace_is_atomic_on_invalid_rule` and `rules_replace_replaces_all_rules_in_order` (Task 2).
- Deactivating the last active profile must leave no active profile and config generation must fall back to bypass + exclusions + catch-all тАФ pinned by `deactivating_last_active_profile_leaves_none` (Task 1) and `no_active_profile_uses_builtin_rules_only` (Task 3).
- Animate UI wrappers must render real switch/tabs/collapsible behavior with a visible tabs indicator тАФ pinned by `switch_renders_radix_root_and_thumb`, `tabs_renders_indicator`, `collapsible_toggles_panel` (Task 4).
- Rebuilt RoutingEditor must create/rename/activate profiles, edit rules in a modal, and batch-save rules тАФ pinned by `routing_editor.test.tsx` cases in Task 5.

---

## Task 1: Storage тАФ drop profile `enabled`, bump schema to v3

**Files:**
- Modify: `apps/desktop/src-tauri/src/storage/schema.sql`
- Modify: `apps/desktop/src-tauri/src/storage/mod.rs`
- Modify: `apps/desktop/src-tauri/src/storage/models.rs`
- Modify: `apps/desktop/src-tauri/src/storage/routing_repo.rs`
- Test: `apps/desktop/src-tauri/src/storage/mod.rs` (unit tests), `apps/desktop/src-tauri/src/storage/routing_repo.rs` (unit tests)

**Interfaces:**
- Consumes: existing tables `routing_profiles` / `routing_rules`, `migrate(conn: &Connection) -> Result<()>`.
- Produces: `RoutingProfile { id, name, is_active, sort, created_at, updated_at }` (no `enabled`); `routing_repo::list_active_rules(&conn)` filters only `p.is_active = 1 AND p.enabled...` removed тЖТ `p.is_active = 1 AND r.enabled = 1`; `routing_repo::update_profile(&conn, id, name)` signature drops `enabled`.

- [ ] **Step 1: Write the failing migration test**

In `storage/mod.rs` add `migrates_v2_routing_profiles_to_v3_without_data_loss`: create a v2 DB with `routing_profiles` (including `enabled`, one active row), `routing_rules`, `settings`; call `migrate`; assert `user_version == 3`, `enabled` column absent, profile name/is_active/sort and rule row unchanged.

- [ ] **Step 2: Run test to verify it fails**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml storage::tests::migrates_v2_routing_profiles_to_v3_without_data_loss -- --exact --test-threads=1`
Expected: FAIL тАФ assertion on user_version/column.

- [ ] **Step 3: Implement v2 тЖТ v3 migration and schema change**

`schema.sql`: `PRAGMA user_version = 3`; remove `enabled` column from `routing_profiles`; index becomes `idx_routing_profiles_active ON routing_profiles(is_active)`. `migrate`: add `if version == 2` branch rebuilding `routing_profiles` (create new table without `enabled`, copy id/name/is_active/sort/created_at/updated_at, drop old, rename, recreate index), set `PRAGMA user_version = 3`. Keep v1 branch chained through v2 then v3. Update `models.rs::RoutingProfile`, `routing_repo` structs/queries and tests accordingly.

- [ ] **Step 4: Add repo behavior tests**

Add `deactivating_last_active_profile_leaves_none`: in `routing_repo.rs`, insert an active profile, call `activate_profile` with another id only after deactivating first; assert `get_active_profile()` returns `None` after explicit deactivate. Adjust `only_one_active_profile_and_disabled_cannot_activate` to test activation exclusivity via `is_active` alone (remove disabled-profile case).

- [ ] **Step 5: Run storage tests to verify they pass**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml storage:: -- --test-threads=1`
Expected: PASS, 0 failures.

- [ ] **Step 6: Commit**

```bash
git add apps/desktop/src-tauri/src/storage
git commit -m "refactor(storage): drop routing profile enabled flag"
```

## Task 2: Commands тАФ rename-only update and atomic rule replace

**Files:**
- Modify: `apps/desktop/src-tauri/src/commands/routing.rs`
- Modify: `apps/desktop/src-tauri/src/commands/mod.rs`
- Modify: `apps/desktop/src-tauri/src/lib.rs`
- Test: `apps/desktop/src-tauri/src/commands/routing.rs` (unit tests), `apps/desktop/src-tauri/src/commands/mod.rs::command_names_registered`

**Interfaces:**
- Consumes: Task 1 `RoutingProfile` without `enabled`, `routing_repo::update_profile(&conn, id, name)`, `list_active_rules`.
- Produces: `routing_rules_replace_impl(state: &AppState, profile_id: String, rules: Vec<RoutingRule>) -> Result<Vec<RoutingRulePayload>, CommandError>`; Tauri command `routing_rules_replace`; payload structs without profile `enabled`; command list includes `routing_rules_replace`, excludes nothing else.

- [ ] **Step 1: Write failing command tests**

In `commands/routing.rs` tests add:
- `rules_replace_replaces_all_rules_in_order`: seed profile with 2 rules, replace with 2 new payload-shaped rules, assert returned list matches submitted remark/outbound/domains/ips and `sort` is `0,1`.
- `rules_replace_is_atomic_on_invalid_rule`: submit one valid + one with empty matchers; assert `InvalidInput` and the old rule list is unchanged.
- `profile_update_rename_only`: assert `profile_update_impl(&state, id, name, enabled)` no longer compiles by removing the `enabled` argument from the call and asserting renamed profile persists.

- [ ] **Step 2: Run tests to verify they fail**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml commands::routing:: -- --test-threads=1`
Expected: FAIL тАФ missing function / wrong arity.

- [ ] **Step 3: Implement command changes**

Remove `enabled` from `RoutingProfilePayload` and `profile_update_impl` (rename-only). Add `rules_replace_impl` with `let _permit = state.permit()?`, validate every rule via existing `validated_outbound` / `validated_matchers` **before** opening the transaction; then in one `unchecked_transaction` delete all rows for `profile_id` and insert new `RoutingRule` rows with `new_id("rtr", ...)`, `sort` from enumerate, JSON-encoded matchers. Return the persisted rows as payloads. Add `#[tauri::command] pub async fn routing_rules_replace(...)`, re-export in `commands/mod.rs`, register in `lib.rs::command_list!`, and add `"routing_rules_replace"` to the sorted assertion in `command_names_registered()`.

- [ ] **Step 4: Run command tests to verify they pass**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml commands:: -- --test-threads=1`
Expected: PASS, 0 failures.

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src-tauri/src/commands apps/desktop/src-tauri/src/lib.rs
git commit -m "feat(commands): replace routing rules atomically"
```

## Task 3: Config generation тАФ no-active fallback unchanged

**Files:**
- Modify: `apps/desktop/src-tauri/src/core/config.rs` (tests only if needed)
- Test: `apps/desktop/src-tauri/src/core/config.rs` unit tests

**Interfaces:**
- Consumes: Task 1 `list_active_rules` now filters only `is_active` + rule `enabled`.
- Produces: no signature change; existing `build_connection_config(snapshot, exclusions, rules, asset_dir)` stays.

- [ ] **Step 1: Add fallback test**

Add `no_active_profile_uses_builtin_rules_only`: call `build_connection_config(&snapshot, &["example.com"], &[], None)`; assert rules contain private bypass, one `field:domain` direct exclusion, catch-all `proxy-out`, and no `block` outbound / no `env`.

- [ ] **Step 2: Run to verify it passes on existing code**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml core::config::tests::no_active_profile_uses_builtin_rules_only -- --exact --test-threads=1`
Expected: PASS тАФ this task is a guard, not a behavior change. If it fails, fix the config builder before proceeding.

- [ ] **Step 3: Remove stale `enabled` references in config tests**

Delete any test helper constructing `RoutingProfile` / `RoutingRule` with the removed `enabled` field so the crate compiles; no production logic changes.

- [ ] **Step 4: Run full Rust suite**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1`
Expected: PASS, 0 failures.

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src-tauri/src/core/config.rs
git commit -m "test(config): pin no-active-profile routing fallback"
```

## Task 4: Shared UI primitives тАФ animated Switch, Tabs with indicator, Collapsible

**Files:**
- Modify: `apps/desktop/src/components/ui/switch.tsx`
- Modify: `apps/desktop/src/components/ui/tabs.tsx`
- Create: `apps/desktop/src/components/ui/collapsible.tsx`
- Test: `apps/desktop/src/components/ui/ui-primitives.test.tsx` (new)

**Interfaces:**
- Consumes: `@animate-ui/react/primitives/radix-ui` (installed via `pnpm install --frozen-lockfile`).
- Produces: local wrappers `Switch({ checked, onCheckedChange, label, disabled? })` unchanged in signature; `Tabs`, `TabsList`, `TabsTrigger`, `TabsHighlight`, `TabsHighlightItem`, `TabsContents`, `TabsContent` keep current export names; new `Collapsible`, `CollapsibleTrigger`, `CollapsiblePanel` wrappers.

- [ ] **Step 1: Write failing primitive tests**

Create `ui-primitives.test.tsx` with:
- `switch_renders_radix_root_and_thumb`: render `<Switch checked={false} onCheckedChange={vi.fn()} label="Active" />`; assert `role="switch"` exists with `aria-label="Active"` and a thumb child.
- `tabs_renders_indicator`: render the existing `Tabs` wrapper with two triggers and `TabsHighlight`; assert `data-slot="tabs-highlight"` exists and moves to the active trigger.
- `collapsible_toggles_panel`: render `Collapsible` with trigger/panel; assert panel hidden initially, visible after click.

- [ ] **Step 2: Run test to verify it fails**

Run: `NX_DAEMON='false' pnpm vitest run apps/desktop/src/components/ui/ui-primitives.test.tsx --root apps/desktop`
Expected: FAIL тАФ collapsible wrapper missing / indicator assertions fail.

- [ ] **Step 3: Rewrite wrappers on Animate UI Radix primitives**

- `switch.tsx`: import `{ Switch } from "@animate-ui/react/primitives/radix-ui"`; render `Switch.Root` + `Switch.Thumb` with current className/aria props and the label span.
- `tabs.tsx`: import `{ Tabs } from "@animate-ui/react/primitives/radix-ui"`; map existing exports onto `Tabs.Root`, `Tabs.List`, `Tabs.Trigger`, `Tabs.Content`, `Tabs.Highlight` (or the installed indicator component name) with `data-slot` attributes preserved; keep `useTabs` re-export if present in the installed API, otherwise drop it and update callers.
- `collapsible.tsx`: import `{ Collapsible } from "@animate-ui/react/primitives/radix-ui"`; export thin wrappers `Collapsible`, `CollapsibleTrigger`, `CollapsiblePanel` with `data-slot` attributes and Tailwind classes.

- [ ] **Step 4: Run primitive tests and full desktop tests**

Run: `NX_DAEMON='false' pnpm vitest run apps/desktop/src/components/ui/ui-primitives.test.tsx --root apps/desktop`
Expected: PASS.
Then: `NX_DAEMON='false' pnpm test`
Expected: PASS, 0 failures (existing Settings/feature tests must adapt to new wrappers).

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src/components/ui
git commit -m "feat(ui): animate switch, tabs indicator, collapsible"
```

## Task 5: Contracts + rebuilt RoutingEditor

**Files:**
- Modify: `packages/contracts/src/schemas.ts`
- Modify: `packages/contracts/src/schemas.test.ts`
- Modify: `apps/desktop/src/pages/Settings.tsx` (only if tabs wrapper API changed)
- Rewrite: `apps/desktop/src/features/routing-editor/RoutingEditor.tsx`
- Modify: `apps/desktop/src/features/routing-editor/routing-editor.test.tsx`
- Modify: `AGENTS.md`, `docs/e2e-checklist.md`

**Interfaces:**
- Consumes: Task 2 commands (`routing_profile_list/create/update(id,name)/activate/remove`, `routing_rules_replace(profileId, rules)`, `routing_rule_list`, `routing_rule_reorder`); Task 4 wrappers.
- Produces: `RoutingProfileSchema` without `enabled`; `RoutingRuleSchema` unchanged; new editor with local state only.

- [ ] **Step 1: Write failing contract and UI tests**

- `schemas.test.ts`: assert `RoutingProfileSchema.parse` strips/rejects `enabled` and accepts `{id,name,isActive,sort,createdAt,updatedAt}`.
- `routing-editor.test.tsx`: mock `invoke`; cases:
  1. `adds profile through modal`: click `Add Profile`, type name, confirm тЖТ `routing_profile_create` invoked with `{name}`, new card appears.
  2. `renames profile via pencil`: click pencil, edit input, confirm тЖТ `routing_profile_update` invoked with `{id, name}` only (no `enabled`).
  3. `activates profile exclusively`: click card switch тЖТ `routing_profile_activate` invoked with `{id}`, other cards' switches off.
  4. `opens rule modal and saves list`: expand panel, click edit on rule, change remark/outbound, confirm modal, click panel `Save` тЖТ `routing_rules_replace` invoked with `{profileId, rules}` containing the edited rule.
  5. `collapsible panel hides and shows rules`: assert rules not visible initially, visible after trigger click.

- [ ] **Step 2: Run tests to verify they fail**

Run: `NX_DAEMON='false' pnpm test`
Expected: FAIL тАФ contract still has `enabled`; editor still table-based.

- [ ] **Step 3: Update contracts**

`RoutingProfileSchema`: remove `enabled`; keep `isActive`. Add nothing else. Update `schemas.test.ts` expectations.

- [ ] **Step 4: Rewrite RoutingEditor**

Structure: header with `Add Profile` button; vertical list of profile cards. Each card: name text + pencil icon toggling inline rename input; activation `Switch` (checked = `isActive`, `onCheckedChange` calls `routing_profile_activate` when enabling and a deactivate path when disabling тАФ use `routing_profile_update` only for rename, so implement deactivation by activating a sentinel? **No**: extend `routing_profile_activate` semantics is out of scope; instead add `routing_profile_deactivate_impl(id)` + command `routing_profile_deactivate` in this task's Rust companion commit, register it, and call it from the switch when turning off. Keep panic-free if last profile deactivated.). `Collapsible` тЖТ `CollapsibleTrigger` ("Rules") + `CollapsiblePanel` with rule cards (remark, outbound badge, enabled switch or indicator, edit/delete buttons, up/down), `Add Rule` button, `Save` button. Rule modal uses existing Dialog wrapper and local draft with `domains`/`ips` textareas split by newline/comma, native `<select>` for outbound, per-rule `enabled` switch. `Save` collects all rule drafts and calls `routing_rules_replace`. Refresh lists after mutations; report failures with `sonner` toast via current notice store. No tables, no inline editor, no Zustand persist.

- [ ] **Step 5: Update docs**

`AGENTS.md`: replace "enable/active flags" with "single activation switch, no enabled flag"; mention batch rule save and new primitives. `docs/e2e-checklist.md`: add manual checks for add/rename/activate/deactivate profile, expand panel, edit rule modal, Save.

- [ ] **Step 6: Run full suites**

Run: `NX_DAEMON='false' pnpm test`
Expected: PASS, 0 failures.
Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1`
Expected: PASS, 0 failures (includes the new deactivate command's command-surface test).

- [ ] **Step 7: Commit**

```bash
git add packages/contracts apps/desktop/src AGENTS.md docs/e2e-checklist.md apps/desktop/src-tauri/src
git commit -m "feat(routing-ui): rebuild settings as profile cards"
```

## Final Verification (after all tasks)

- `NX_DAEMON='false' pnpm test` green.
- `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1` green.
- Real xray installer smoke remains operator-only; no config-generation behavior change expected.

## Self-Review Notes

- Spec coverage: goals mapped to Tasks 1тАУ5; anti-goals pinned in Review Focus.
- Type consistency: `RoutingProfile` without `enabled`, `routing_rules_replace(profileId, rules)`, wrappers keep existing export names.
- Deactivation requires a new `routing_profile_deactivate` command because the spec forbids keeping `enabled` and rename-only update cannot flip `is_active`; added in Task 5 with registration + surface test.
- No drag-and-drop, no new rule fields, no persisted UI state.
