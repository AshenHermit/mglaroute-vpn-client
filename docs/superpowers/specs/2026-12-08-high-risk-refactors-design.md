# Refactoring Plan: High-Risk Items

## Overview
Addressing four remaining high-risk refactors:
1. SAFE_CODES drift (TS/Rust mismatch).
2. shell capability reduction.
3. SettingsForm optimistic rollback and closure updates.
4. `commands/mod.rs` domain split.

## Design

### 1. SAFE_CODES drift
Shared error-code union in `packages/contracts/src/errors.ts` (new) exported from `packages/contracts/src/index.ts`. Rust `CommandError::code()` maps to this union. Add a test in `packages/contracts/src/errors.test.ts` verifying mapping consistency.

### 2. Shell capability
Remove `shell:allow-open` from `default.json` and ensure Rust `tauri_plugin_shell::open::open` is safe via URL validation (currently `update_open_releases` checks).

### 3. SettingsForm
- `setText`: Use functional `setForm` update: `setForm((current) => (current ? { ...current, [field]: value } : current))`.
- `toggle`: Functional `setForm` update and add `try/catch` rollback:
```ts
const rollbackValue = form[field];
setForm(current => current ? { ...current, [field]: checked } : current);
const success = await persist({ [field]: checked });
if (!success) {
  setForm(current => current ? { ...current, [field]: rollbackValue } : current);
}
```

### 4. `commands/mod.rs` domain split
Move infrastructure and domain logic into submodules as specified in the exploration map: `commands/shared.rs`, `commands/reconnect.rs`, etc. `commands/mod.rs` becomes a thin facade (only `pub use`/`pub(crate) use`). Keep tests in place for low-risk transition.

## Risks
- `commands/mod.rs` split: potential import breakages if `lib.rs` depends on non-exported items.
- SettingsForm: incorrect functional update breaking current form behavior.

## Action Plan
- Invoke `writing-plans`.
- Execute all tasks.
- Final whole-branch review.
