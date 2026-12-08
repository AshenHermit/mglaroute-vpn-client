# Input clearing and placeholders Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make every desktop input visually clearable and give numeric inputs helpful placeholders without changing save semantics.

**Architecture:** Text inputs and textareas already use string drafts and block Save for required values; this plan only adds placeholder copy and regression tests around the numeric drafts and subscription interval behavior. No shared form abstraction or backend change.

**Tech Stack:** Tauri v2, React 18, TypeScript strict, Vitest + Testing Library.

**Spec:** `docs/superpowers/specs/2026-12-06-input-clearing-placeholders-design.md`

## Global Constraints

- Keep all user-visible strings in English.
- Do not change SQLite schemas, contracts, or Rust commands.
- Preserve clearing behavior: blank settings number drafts omitted from Save patch; blank subscription interval restores stored value on blur.
- Required text fields continue blocking Save with existing notices.

## Review Focus

- Blank number draft remains visually empty after typing and deleting; existing test covers it.
- Blank subscription interval remains empty while focused; existing test covers it.
- Feed limit can be fully cleared; add a test in `subscription-dialog.test.tsx`.
- Placeholder copy appears on every numeric input: add assertions in the existing settings/subscription tests where practical.
- Subscription name placeholder must not say `Optional`; assert concrete placeholder text.

---

### Task 1: Placeholders and regression tests

**Files:**
- Modify: `apps/desktop/src/features/settings-form/SettingsForm.tsx`
- Modify: `apps/desktop/src/features/subscription-list/SubscriptionList.tsx`
- Modify: `apps/desktop/src/features/subscription-list/SubscriptionDialog.tsx`
- Test: `apps/desktop/src/features/settings-form/settings-form.test.tsx`
- Test: `apps/desktop/src/features/subscription-list/subscription-list.test.tsx`
- Test: `apps/desktop/src/features/subscription-list/subscription-dialog.test.tsx`

**Interfaces:**
- Consumes: existing `NumberInput({ label, value, onChange, min?, max? })`; `value` is `number | string`.
- Produces: numeric inputs with `placeholder` attributes; no new exported symbols.

- [ ] **Step 1: Add failing tests for placeholder copy and clearable feed limit**

In `settings-form.test.tsx`, extend the existing settings render test or add a small test that asserts placeholders `e.g. 15 minutes`, `e.g. 2000 ms`, `1-20`, `e.g. 60 seconds`, `e.g. 1080` appear for the five `NumberInput`s by label.

In `subscription-list.test.tsx`, extend the interval test to assert the interval input has placeholder `e.g. 15 minutes`.

In `subscription-dialog.test.tsx`, add a test that types into the feed Limit input, clears it via `clear()`, asserts the input value is `""`, and asserts the placeholder is `1-1000`; also assert the subscription-name placeholder is `e.g. My subscription` and generated-feed-URL placeholder is `Generated link appears here`.

In `settings-form.test.tsx`, also assert the Ping URL placeholder is `https://www.google.com/generate_204`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `pnpm --filter @mglaroute/desktop test -- --run src/features/settings-form/settings-form.test.tsx src/features/subscription-list/subscription-list.test.tsx src/features/subscription-list/subscription-dialog.test.tsx`
Expected: FAIL on missing placeholders and/or name placeholder text.

- [ ] **Step 3: Implement placeholder copy**

In `SettingsForm.tsx`, extend `NumberInput` with an optional `placeholder` prop and pass it through to `<Input>`; set the five labels' placeholders as asserted. Add the sample Ping URL placeholder to the text `<Input>`.

In `SubscriptionList.tsx`, add `placeholder="e.g. 15 minutes"` to the interval `<Input>`.

In `SubscriptionDialog.tsx`, change the subscription name placeholder from `Optional` to `e.g. My subscription`; add `placeholder="1-1000"` to the feed limit `<Input>` and `placeholder="Generated link appears here"` to the generated URL `<Input>`.

- [ ] **Step 4: Run tests to verify they pass**

Run: same command as Step 2.
Expected: PASS.

- [ ] **Step 5: Run the full desktop suite once**

Run: `pnpm --filter @mglaroute/desktop test`
Expected: PASS (jsdom `window.scrollTo` warnings are pre-existing).

- [ ] **Step 6: Commit**

```bash
git add docs/superpowers/specs/2026-12-06-input-clearing-placeholders-design.md docs/superpowers/plans/2026-12-06-input-clearing-placeholders.md apps/desktop/src/features/settings-form/SettingsForm.tsx apps/desktop/src/features/subscription-list/SubscriptionList.tsx apps/desktop/src/features/subscription-list/SubscriptionDialog.tsx apps/desktop/src/features/settings-form/settings-form.test.tsx apps/desktop/src/features/subscription-list/subscription-list.test.tsx apps/desktop/src/features/subscription-list/subscription-dialog.test.tsx
git commit -m "fix: make inputs clearable with placeholders"
```
