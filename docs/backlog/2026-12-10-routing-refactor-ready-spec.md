# Backlog Ready Spec — Routing refactor

## Verdict

READY WITH RISKS

## Source

Brief / backlog items (operator, 2026-12-10):

- `непонятно зачем и activate и switch для включения(?) оставить только switch и использовать для активации одного профиля, остальные выключаются`
- `переработать UI Routing он сейчас не удобный: это будет просто список cards как в настройках service profiles. при создании/редактировании открывается модальное окно, его содержимое разделено на две половины, слева небольшая панель со всеми Rules, быстрой инфо о них и выключателями, и справа основная панель больше, там настройки выбранного Rule; для мобильных устройств это модальное окно не горизонтальное а вертикальное, и список rules состоит просто из кнопок с названиями правил, и этот список горизонтальный и может перелистываться с помощью Carousel https://animate-ui.com/docs/primitives/animate-ui/carousel`
- `Enabled у rules должен быть с switch компонентом`

Operator decisions during spec review:

- Remove profile `enabled`; keep only `isActive`. One profile switch activates
  that profile and clears `isActive` on all others.
- Add/edit profile uses one modal: name + rules; one Save.

Branch: `feat/routing-refactor` (switched from clean `main`, HEAD `64a9dba`).

Related issues: GitHub issue list checked (`gh issue list --state all`): only
closed issue `#9 «логирование»`, unrelated. No duplicate issue.

Related code:

- `apps/desktop/src/features/routing-editor/RoutingEditor.tsx` — current
  two-pane editor: profile list + name field + inline rule table. Profile card
  has both an `Activate` button (`routing_profile_activate`) and an `enabled`
  switch (`routing_profile_update`), rule rows have plain `Enabled` text, not
  a switch.
- `apps/desktop/src/features/routing-editor/routing-editor.test.tsx` — asserts
  current activation, toggle, create, rule edit tests.
- `apps/desktop/src/features/service-profile-editor/ServiceProfileEditor.tsx`
  and `ServiceProfileDialog.tsx` — reference card list + one Add/Edit dialog.
- `apps/desktop/src/pages/Settings.tsx` → renders `RoutingEditor` in Routing tab.
- `packages/contracts/src/schemas.ts` — `RoutingProfileSchema` carries
  `enabled` and `isActive`; `RoutingRuleSchema` carries `enabled` and existing
  rule fields.
- `packages/contracts/src/commands.ts` — `routing_profile_update` args include
  `enabled`; commands `routing_profile_activate`, `routing_rule_create/update/
  remove/reorder` already exist.
- `apps/desktop/src-tauri/src/commands/routing.rs` — `profile_update_impl(id,
  name, enabled)`, `profile_activate_impl(id)`; rule CRUD and reorder already
  implemented.
- `apps/desktop/src-tauri/src/storage/routing_repo.rs` — `update_profile(id,
  name, enabled)`, `activate_profile(id)` (clears all `is_active`, sets one),
  `get_active_profile` filters `is_active = 1 AND enabled = 1`,
  `list_active_rules` used by connection config.
- `apps/desktop/src-tauri/src/storage/schema.sql` — `routing_profiles.enabled
  INTEGER NOT NULL DEFAULT 1`, `is_active`, index `(is_active, enabled)`;
  `PRAGMA user_version = 8`.
- `apps/desktop/src-tauri/src/storage/mod.rs` — sequential migrations v1→v8;
  no column-drop migration yet.
- `apps/desktop/src/components/ui/{card,dialog,switch}.tsx` — local animated
  wrappers. No `carousel.tsx` yet. `components.json` already registers
  `@animate-ui` registry at `https://animate-ui.com/r/{name}.json`.
- `apps/desktop/node_modules/@animate-ui/react/dist/primitives/carousel/` —
  installed package exports `useEmblaCarousel`, `CarouselDots`,
  `CarouselCounter`, not the shadcn Radix parts. `embla-carousel-react` not
  installed yet.
- `docs/superpowers/specs/2026-11-28-routing-ui-redesign-design.md` — older
  proposed design covering the same two flags and card UI; never accepted,
  stack details stale (React 18 / Tailwind 3 / v2 schema). Treat as historical
  intent; this spec supersedes it for current work.

## User Outcome

Routing settings show a vertical stack of profile cards like Service Profiles.
Each card has one switch: on = this profile is active, all others become
inactive. Add/Edit opens one modal: a compact rule list on the left (each rule
has a switch), a larger editor on the right for the selected rule. On narrow
screens the modal stacks vertically and the rule list becomes a horizontal,
swipeable Carousel of rule-name buttons.

## Problem

Current Routing UI has two competing profile flags and two controls: an
`enabled` switch and an `Activate` button. Activation does not clear `enabled`
on other profiles; `get_active_profile` filters on both, so state is hard to
reason about. The inline two-pane rule table is awkward on narrow screens, and
rule `Enabled` is plain text instead of a switch.

## Scope

In:

- Remove profile `enabled` from contract, Rust payload, repo, schema and UI.
  Keep `isActive` as the single profile state.
- One switch per profile card. Switching on a profile clears `isActive` on all
  others in one transaction; switching off leaves no active profile.
- Profile cards as a vertical stack modelled on `ServiceProfileEditor`.
- One modal for Add/Edit profile: name field + rule list + selected-rule editor.
- Left rule panel: compact list with rule name/remark, outbound, address-count
  info and a `Switch` for each rule's `enabled`.
- Right panel: fields for selected rule (remark, outbound, domains, ips),
  Add rule, Remove rule, reorder controls, Save/Cancel.
- Narrow/mobile layout: modal becomes vertical; rule list becomes a horizontal
  Carousel of rule-name buttons using Animate UI Carousel / Embla, swipeable,
  with visible current-rule indication. Rule switches remain available for the
  selected rule and/or via a compact control per button (see Risks).
- Rule `enabled` toggles use the shared animated `Switch`, including in the
  compact list. Existing `routing_rule_update` persists the toggle.
- Keep all rule fields, validation, sort order, config generation, active-rule
  selection and command registration behaviour intact apart from the profile
  flag change.

Out:

- No new rule fields (port/protocol/network/inboundTag/process/DNS).
- No import/export of routing formats.
- No change to connection, probe, supervisor, platform or updater code.
- No visual redesign outside Routing.
- No change to service profiles, subscriptions, settings or server tables.
- No persisted UI state in Zustand; modal selection is session-local component
  state.

## Proposed Implementation Direction

Likely files/modules:

- `packages/contracts/src/schemas.ts` — remove `enabled` from
  `RoutingProfileSchema`; keep `RoutingRuleSchema.enabled`.
- `packages/contracts/src/commands.ts` — `RoutingProfileUpdateArgsSchema`
  becomes `{ id, name }`; `routing_profile_activate` stays.
- `packages/contracts/src/schemas.test.ts`,
  `packages/contracts/src/commands.test.ts` — update expected shapes.
- `apps/desktop/src-tauri/src/storage/schema.sql` —
  `PRAGMA user_version = 9`; drop `enabled` from `routing_profiles`, adjust
  index to `(is_active)`. Keep `routing_rules.enabled`.
- `apps/desktop/src-tauri/src/storage/mod.rs` — v8→v9 migration for existing
  DBs. SQLite 3.35+ supports `DROP COLUMN` (bundled rusqlite 0.32 ships a
  recent SQLite); if avoiding drop, rebuild `routing_profiles` via create/copy/
  drop/rename in a transaction. Preserve `id`, `name`, `is_active`, `sort`,
  timestamps. Previously enabled-but-inactive profiles become plain inactive
  profiles; no auto-activation.
- `apps/desktop/src-tauri/src/storage/routing_repo.rs` — `update_profile(id,
  name)`; `activate_profile(id)` no longer checks `enabled`;
  `get_active_profile` filters only `is_active = 1`; `list_active_rules`
  unchanged.
- `apps/desktop/src-tauri/src/commands/routing.rs` — update
  `RoutingProfilePayload`, `profile_update_impl`, command signature and tests;
  `profile_activate_impl` keeps single-active transaction.
- `apps/desktop/src-tauri/src/lib.rs` / `commands/mod.rs` — command names stay
  the same; only update result/list assertions for payload shape.
- `apps/desktop/src/features/routing-editor/RoutingEditor.tsx` — replace with
  card list + modal orchestration; no inline rule table.
- New `apps/desktop/src/features/routing-editor/RoutingProfileDialog.tsx` —
  Add/Edit modal, draft state, Save/Cancel, desktop two-column and mobile
  stacked/Carousel layout.
- New `apps/desktop/src/components/ui/carousel.tsx` — shadcn-style Carousel
  parts using `@animate-ui/react/primitives/carousel`'s `useEmblaCarousel`;
  add `embla-carousel-react` dependency. Verify installed Animate UI API;
  `CarouselDots`/`CarouselCounter` can be used for current-rule indication.
- `apps/desktop/src/features/routing-editor/routing-editor.test.tsx` — rewrite
  for cards, one profile switch, modal open/save, rule switch.
- `apps/desktop/src-tauri/src/storage/mod.rs` and routing repo tests —
  migration assertions and single-active invariant.
- `AGENTS.md` — record behaviour and new schema version when implementation
  lands.

Implementation notes:

- Do not use the old 2026-11-28 design's command plan (`routing_rules_replace`,
  `routing_profile_update` removal). Keep existing commands; the one modal can
  call existing `routing_rule_create/update/remove/reorder` for rule edits and
  `routing_profile_create/update/activate` for the profile. Save must show a
  fixed safe error on any failed command and re-fetch authoritative rows.
- Focus the selected rule on left-click; switching a rule must not change the
  editor selection. Keep `enabled` toggle local-optimistic only after a
  successful `routing_rule_update`.
- Carousel behaviour: use `@animate-ui/react/primitives/carousel`
  `useEmblaCarousel` with shadcn Carousel parts; source docs specify
  `npm install @animate-ui/react motion`, then `shadcn add carousel` +
  `animate-ui animate carousel`. Repo already has Animate UI and motion;
  only `embla-carousel-react` is missing. Embla handles horizontal swipe and
  can scroll to the selected rule button via `scrollTo`.
- One modal path for Add: draft starts with empty name and no rules; Save
  creates the profile, then creates rules in sort order. If a rule create
  fails, show a notice and keep the modal open; do not leave a half-created
  rule list without notice.
- Reuse `Dialog`, `Card`, `Switch`, `Button`, `Input`, `Textarea`, `Select`
  wrappers and existing `invoke` typed surface. No new safe codes needed:
  reuse existing `invalid_input`/`not_found`/busy codes and fixed notices.

Reuse existing code:

- `ServiceProfileEditor`/`ServiceProfileDialog` for card-list + modal pattern.
- `routing_repo::activate_profile` transaction for single-active semantics.
- Existing rule CRUD/reorder commands and `routing_rule_update` for `enabled`.
- `useAppStore.setNotice` for fixed, safe error messages.

## Acceptance Criteria

- [ ] `RoutingProfileSchema` and Rust payload have no `enabled` field;
      `RoutingRuleSchema.enabled` remains and is a Zod boolean.
- [ ] Database at `user_version = 9`; existing v8 databases migrate without
      data loss of names/rules/sort/timestamps; no `enabled` column on
      `routing_profiles`.
- [ ] Routing tab shows only a vertical list of profile cards; no inline rule
      table, no separate Add-name dialog.
- [ ] Each profile card has exactly one switch; turning it on clears
      `isActive` on all other profiles in one transaction; turning it off
      leaves no active profile.
- [ ] Connection config still uses rules of the single active profile;
      no active profile means user routing rules are absent (existing
      behavior).
- [ ] Add and Edit open the same modal with a name field and two content
      panels on desktop; the left panel lists every rule with name/remark,
      outbound, domain/IP count and an animated Switch for `enabled`.
- [ ] Right panel edits the selected rule's remark, outbound (`proxy`/
      `direct`/`block`), domains and IPs; Add/Remove/Reorder available.
- [ ] Rule `enabled` switch calls `routing_rule_update`; visible state changes
      only after a successful update; failure leaves previous state and shows
      a fixed notice.
- [ ] Below the narrow breakpoint the modal stacks vertically and the rule
      list becomes a horizontal swipeable Carousel of rule-name buttons;
      selecting a button opens that rule in the editor below; current rule is
      visibly indicated.
- [ ] Routing rule validation, sort order, active-rule generation, safe
      notices, command registry and all existing automated tests stay green or
      are updated intentionally.

## Validation

Automated:

- `pnpm test` (Nx + scripts) — TS contracts, routing editor, settings page,
  shared UI tests.
- `pnpm --filter @mglaroute/desktop build` — strict TS compile + Vite build.
- `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml -- --test-threads=1` —
  Rust routing command, repo and migration tests.
- Add tests: v8→v9 migration drops `enabled`; activating one profile leaves
      exactly one `is_active = 1` (and deactivation leaves zero); profile
      payload has no `enabled`; TS/Rust payload drift covered by existing
      contract tests.
- Add frontend tests: card renders one switch; switch invokes
      `routing_profile_activate`; rule switch invokes `routing_rule_update`
      with flipped `enabled`; Add opens the shared modal; narrow-screen
      Carousel renders one button per rule and selects a rule.

Manual:

- Routing tab: create profile with two rules from the modal; verify card list
  and rule switches.
- Switch profile A on, then profile B on; verify only B is active and its
  rules are applied to a fresh connection. Switch B off; verify no active
  profile and no user routing rules in a fresh config.
- Narrow the window: open Edit; verify vertical modal, horizontal rule button
  carousel, swipe/scroll and current-rule indicator.
- Toggle a rule off in the left panel; verify it is excluded from the next
  connection config and the switch state survives restart.

## Risks And Dependencies

- Removing a SQLite column needs a deliberate v8→v9 migration; table rebuild is
  safer than `DROP COLUMN` for older SQLite, but must preserve FK-referenced
  rules. Doing this wrong can orphan or delete rules — migration tests are
  mandatory.
- Command count stays 35 (no new commands), but arg/payload shapes change;
  `commands.test.ts` and `command_names_registered()` must be updated together
  to avoid silent contract drift.
- `embla-carousel-react` is not installed. Animate UI docs require shadcn
  Carousel parts plus the animated `useEmblaCarousel`; if CLI generation does
  not fit local wrappers, implement local parts manually against the documented
  API. Test in jsdom may need `scrollTo` mocks.
- Mobile Carousel of rule-name buttons must keep per-rule `enabled` switches
  accessible; if switches are not embedded in buttons, provide a compact
  switch beside each button, otherwise narrow-screen users lose rule toggles.
- Existing "add rules after profile creation" flow changes to one modal Save;
  any failure mid-save can leave a profile with partial rules. Show a safe
  notice and re-fetch; do not claim success.
- Older 2026-11-28 design proposed a batch replace command and a different
  migration; it is not accepted and must not drive implementation.
- `AGENTS.md` still describes the old routing behavior; update in the same
  branch after implementation.

## Open Questions

- None blocking. Operator chose single `isActive` and one modal for Add/Edit.

## GitHub Issue Body

```markdown
### Routing refactor

Backend:
- Remove routing profile `enabled` (contract, Rust, SQLite, UI). Keep only
  `isActive`. One profile switch = activate; other profiles are deactivated.
- Keep `enabled` on rules; toggles use the shared Switch component.

UI:
- Routing tab becomes a vertical list of profile cards (Service Profiles style).
- Add/Edit opens one modal: name + compact rule panel on the left (rule info
  and switches), larger selected-rule editor on the right.
- Narrow screens: modal stacks vertically; rule list is a horizontal swipeable
  Animate UI Carousel of rule-name buttons.

Acceptance:
- single-active invariant enforced in one transaction;
- v8→v9 SQLite migration preserves rules;
- no inline rule table; one profile switch;
- rule switches persist via `routing_rule_update`;
- pnpm test, desktop build and cargo test green.
```
