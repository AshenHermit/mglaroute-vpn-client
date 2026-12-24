# Deep Probe Toggle Fix Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make the "Deep probe enabled" switch in General Settings persist off/on by fixing the `settings_update` Rust argument name mismatch, and pin command-arg/contract key parity with a regression test.

**Architecture:** Tauri derives command argument keys from Rust parameter names in camelCase; the frontend sends `SettingsPatch` keys from `packages/contracts/src/schemas.ts`. Rename the one mismatched Rust parameter so the derived key matches the contract, keep internal storage field and response JSON key unchanged, and add a source-level parity test that parses both the contract keys and the Rust `settings_update` signature.

**Tech Stack:** Rust (Tauri v2 commands, serde), TypeScript (Zod contracts, vitest).

**Spec:** `docs/backlog/2026-12-24-android-background-desktop-single-instance-settings-dev-isolation-ready-spec.md` → Item 3.

## Global Constraints

- No public contract change: `SettingsSchema`, `SettingsPatchSchema`, `SettingsPayload` JSON key `serviceDeepProbeEnabled`, and SQLite column `service_probe_deep_enabled` all stay as-is.
- Default `serviceDeepProbeEnabled = true` and per-URL `deepProbe` override semantics unchanged.
- Never log subscription URLs, credentials or raw config; `settings` operations log safe codes only.
- All `settings_update` optional argument keys must exactly match `SettingsPatchSchema` keys (camelCase of Rust parameter names).

## File Structure

- Modify: `apps/desktop/src-tauri/src/commands/settings.rs` — parameter rename + parity regression test.
- Test: `packages/contracts/src/errors.test.ts` or a new `packages/contracts/src/settings-args.test.ts` — contract-side key list (optional; Rust test is authoritative).

### Review Focus

- Silent-ignore failure mode: an unknown camelCase argument in `settings_update` is ignored by Tauri's deserializer rather than rejected, so a typo cannot be caught at runtime by type checking. The Rust parity test must fail if any Rust parameter's camelCase name diverges from the contract's `SettingsPatchSchema` key set, and must specifically fail if `service_probe_deep_enabled` (the old name) returns.
- `saveAll` bulk path sends `{ ...form }` with all keys; same `settings_update` signature, so parity covers it.
- Response key must remain `serviceDeepProbeEnabled`; existing `settings_payload_uses_contract_field_name_for_deep_probe` test covers output.

---

### Task 1: Rename `settings_update` parameter and add key-parity regression test

**Files:**
- Modify: `apps/desktop/src-tauri/src/commands/settings.rs:73-179`, `:181-210`
- Test: `packages/contracts/src/schemas.test.ts` (verify `serviceDeepProbeEnabled` patch key exists)

**Interfaces:**
- Consumes: `SettingsPatchSchema` keys in `packages/contracts/src/schemas.ts:122-175`.
- Produces: `settings_update` accepts camelCase key `serviceDeepProbeEnabled` mapping to `value.service_probe_deep_enabled`.

- [ ] **Step 1: Write the failing parity test in `apps/desktop/src-tauri/src/commands/settings.rs`**

Add to `mod tests`:

```rust
    #[test]
    fn settings_update_arg_keys_match_contract_patch_schema() {
        let source = include_str!("../../../../../../packages/contracts/src/schemas.ts");
        let schema_start = source
            .find("export const SettingsSchema = z.object({")
            .expect("SettingsSchema must exist");
        let schema_end = source[schema_start..]
            .find("});")
            .expect("SettingsSchema must close");
        let schema = &source[schema_start..schema_start + schema_end];
        let contract_keys: std::collections::BTreeSet<&str> = schema
            .lines()
            .filter_map(|line| {
                let trimmed = line.trim();
                let key = trimmed.split(':').next()?.trim();
                if key.chars().all(|c| c.is_ascii_lowercase() || c == '_') && !key.is_empty() {
                    Some(key)
                } else {
                    None
                }
            })
            .collect();

        let command = include_str!("settings.rs");
        let fn_start = command
            .find("pub async fn settings_update(")
            .expect("settings_update must exist");
        let fn_end = command[fn_start..]
            .find(") -> Result<SettingsPayload, CommandError>")
            .expect("settings_update signature must close");
        let signature = &command[fn_start..fn_start + fn_end];
        let rust_keys: std::collections::BTreeSet<String> = signature
            .lines()
            .skip(2) // skip `state: State<'_, AppState>` and the fn line
            .filter_map(|line| {
                let trimmed = line.trim();
                let name = trimmed.split(':').next()?.trim();
                if name.starts_with("state") { return None; }
                let mut camel = String::new();
                let mut upper = false;
                for c in name.chars() {
                    if c == '_' { upper = true; }
                    else if upper {
                        camel.extend(c.to_uppercase());
                        upper = false;
                    } else {
                        camel.push(c);
                    }
                }
                if camel.is_empty() { None } else { Some(camel) }
            })
            .collect();

        let expected: std::collections::BTreeSet<String> =
            contract_keys.iter().map(|k| (*k).to_string()).collect();
        assert_eq!(
            rust_keys, expected,
            "settings_update Rust arg keys must match SettingsSchema keys (camelCase)"
        );
        assert!(
            rust_keys.contains("serviceDeepProbeEnabled"),
            "deep probe toggle must use the contract key"
        );
    }
```

Note: `include_str!` path must be verified against `CARGO_MANIFEST_DIR` (`apps/desktop/src-tauri/src/commands/settings.rs` → `../../../../../../packages/contracts/src/schemas.ts` from `src/commands/` up: `commands`→`src`→`src-tauri`→`desktop`→`apps`→root = 5 `..`; use `concat!(env!("CARGO_MANIFEST_DIR"), "/../../../packages/contracts/src/schemas.ts")` which resolves `src-tauri`→`desktop`→`apps`→root = 3 `..`). Use the `concat!` form.

- [ ] **Step 2: Run test to verify it fails**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml settings_update_arg_keys_match_contract_patch_schema -- --test-threads=1`
Expected: FAIL — `rust_keys` contains `serviceProbeDeepEnabled` instead of `serviceDeepProbeEnabled`.

- [ ] **Step 3: Rename Rust parameter in `settings_update`**

In `apps/desktop/src-tauri/src/commands/settings.rs`, replace `service_probe_deep_enabled: Option<bool>,` in the `settings_update` signature with `service_deep_probe_enabled: Option<bool>,` and the assignment `if let Some(input) = service_probe_deep_enabled { value.service_probe_deep_enabled = input; }` with `if let Some(input) = service_deep_probe_enabled { value.service_probe_deep_enabled = input; }`. Keep `SettingsPayload.service_probe_deep_enabled` and its `#[serde(rename = "serviceDeepProbeEnabled")]` unchanged.

- [ ] **Step 4: Run test to verify it passes**

Run: `$env:TAURI_CONFIG='{"bundle":{"externalBin":[],"resources":[]}}'; cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml settings -- --test-threads=1`
Expected: PASS (all settings tests, including the new parity test and `settings_payload_uses_contract_field_name_for_deep_probe`).

- [ ] **Step 5: Run contract and full Rust tests**

Run: `pnpm test`
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add apps/desktop/src-tauri/src/commands/settings.rs
git commit -m "fix(settings): align deep probe arg key with contract"
```
