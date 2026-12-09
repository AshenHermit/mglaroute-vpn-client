# High-Risk Refactors Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Address four high-risk technical debt items: SAFE_CODES drift, shell capability tightening, SettingsForm optimistic rollback/closure fixes, and `commands/mod.rs` domain-based split.

**Architecture:** 
1. `packages/contracts`: create shared `errors.ts` for CommandError codes, sync with Rust.
2. `apps/desktop/src-tauri/capabilities/default.json`: remove `shell:allow-open`, ensure Rust validation is sufficient.
3. `apps/desktop/src/features/settings-form`: rewrite `setText`/`toggle` with functional `setForm` and add rollback logic for `persist`.
4. `apps/desktop/src-tauri/src/commands`: modularize `mod.rs` by domain, keeping re-exports for API compatibility.

**Tech Stack:** TypeScript, Rust (Tauri).

**Spec:** `docs/superpowers/specs/2026-12-08-high-risk-refactors-design.md`

## Global Constraints
- Do not break existing API consumers in `lib.rs` (module facade in `mod.rs` must re-export all).
- SettingsForm must be functional and performant; no lost state in keystrokes.
- Rust CommandError code consistency is verified by new tests.
- `update.rs` text-assertion tests in integration suit must pass (no renames).

## Review Focus
1. SettingsForm optimistic rollback failure state: handled by `setNotice` + state revert.
2. `commands/mod.rs` split: breakages in `lib.rs` or `command_names_registered` test.
3. SAFE_CODES: drift between `CommandError` variants and `SAFE_CODES` TS allowlist.
4. Shell capability: `tauri_plugin_shell::open` bypassed by Rust vs. frontend.
5. Error sanitizer: `&` issue in logs.

---

### Task 1: SAFE_CODES drift
**Files:**
- Create: `packages/contracts/src/errors.ts`
- Modify: `packages/contracts/src/index.ts`, `apps/desktop/src/lib/invoke.ts`, `apps/desktop/src-tauri/src/commands/mod.rs`
- Test: `packages/contracts/src/errors.test.ts`

**Interfaces:**
- Produces: `CommandErrorCode` union type in `packages/contracts`.

- [x] **Step 1: Write failing test in `packages/contracts/src/errors.test.ts` asserting drift**
- [x] **Step 2: Create `packages/contracts/src/errors.ts` with correct `CommandErrorCode` enum**
- [x] **Step 3: Modify `invoke.ts` to use new enum**
- [x] **Step 4: Update Rust `CommandError::code` to match**
- [x] **Step 5: Run tests to verify pass**
- [x] **Step 6: Commit**

### Task 2: Shell capability tightening
**Files:**
- Modify: `apps/desktop/src-tauri/capabilities/default.json`

**Interfaces:**
- Consumes: `update_open_releases` (Rust side)

- [x] **Step 1: Run integration tests to ensure current baseline**
- [x] **Step 2: Remove `shell:allow-open` from `default.json`**
- [x] **Step 3: Verify with `cargo test` and manual smoke**
- [x] **Step 4: Commit**

### Task 3: SettingsForm functional fixes
**Files:**
- Modify: `apps/desktop/src/features/settings-form/SettingsForm.tsx`
- Test: `apps/desktop/src/features/settings-form/settings-form.test.tsx`

- [x] **Step 1: Add failing test for `setText` concurrent edit loss**
- [x] **Step 2: Add failing test for `toggle` lack of rollback on failure**
- [x] **Step 3: Fix `setText` closure capture with functional update**
- [x] **Step 4: Fix `toggle` with functional update + rollback logic**
- [x] **Step 5: Run tests and verify pass**
- [x] **Step 6: Commit**

### Task 4: Error sanitizer fix
**Files:**
- Modify: `apps/desktop/src/lib/frontend-log.ts`
- Test: `apps/desktop/src/lib/frontend-log.test.ts`

- [x] **Step 1: Add failing test for `&` in log message**
- [x] **Step 2: Refine sanitizer regex in `frontend-log.ts`**
- [x] **Step 3: Verify pass**
- [x] **Step 4: Commit**

### Task 5: commands/mod.rs domain split
**Files:**
- Create: `apps/desktop/src-tauri/src/commands/shared.rs`, `apps/desktop/src-tauri/src/commands/reconnect.rs`, `apps/desktop/src-tauri/src/commands/platform.rs`
- Modify: `apps/desktop/src-tauri/src/commands/mod.rs`

- [x] **Step 1: Move items to new modules, adjust imports, maintain facade in `mod.rs`**
- [x] **Step 2: Verify `cargo test` still passes (mod.rs test module remains)**
- [x] **Step 3: Commit**
