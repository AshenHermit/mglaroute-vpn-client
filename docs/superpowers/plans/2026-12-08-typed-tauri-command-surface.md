# Typed Tauri command surface — implementation plan

Spec: `docs/superpowers/specs/2026-12-08-typed-tauri-command-surface-design.md`

## File map

- Create `packages/contracts/src/commands.ts`
- Modify `packages/contracts/src/index.ts`
- Modify `apps/desktop/src/lib/invoke.ts`
- Modify production call sites under `apps/desktop/src/**/*.ts(x)`
- Modify tests that pass explicit schemas
- Possibly update Rust test constant expected list only if a command name is
  discovered missing; current count is 36.

## Task 1 — Write failing contract test for command registry

Files: `packages/contracts/src/commands.test.ts`

- Add a test asserting:
  - `COMMANDS` has exactly the 36 names in Rust `COMMAND_NAMES`
    (`app_version` … `update_open_releases`).
  - For no-arg commands, `COMMANDS[name].args` is `EmptyArgsSchema`.
  - For arg-bearing commands, known samples parse/strip as expected.
- Run `pnpm --filter @mglaroute/contracts test`; fail because `commands.ts` does
  not exist yet.

## Task 2 — Add `COMMANDS` registry to contracts

Files: `packages/contracts/src/commands.ts`, `packages/contracts/src/index.ts`

- Import Zod schemas already defined in `schemas.ts`.
- Define minimal `EmptyArgsSchema = z.object({})` and argument schemas:
  - `id`: `{ id: z.string() }`
  - `subscriptionUpdate`: `{ id, name, url, enabled, autoRefetchMinutes?, lastError? }`
    matching current call sites and Rust patch shape
  - `serviceProfileCreate/Update`: `{ name, testUrls }` / `{ id, name, testUrls }`
  - `settingsUpdate`: `SettingsPatchSchema`
  - `connectionConnect`: `{ profileId: z.string() }`
  - `routingProfileCreate/Update/Activate/Remove`: `{ name, ... }` / `{ id, ... }`
  - `routingRuleCreate/Update/Remove/Reorder`: current `{ profileId, rule fields }`
    / `{ id, ... }` / `{ id, direction? }`
- Define `COMMANDS` as a const mapping each name to `{ args, response }`:
  - list commands → arrays of existing schemas
  - mutating commands → entity schema or `z.boolean()` / `z.null()`
  - `subscription_add` → `RefreshResultSchema`
  - `probe_run` → `ProbeResultSchema`, `probe_cancel` → `z.boolean()`
  - `app_version` → `z.string()`
  - `platform_info`, `anti_dpi_*`, `update_*` → existing schemas
- Export `CommandName`, `CommandArgs<K>`, `CommandResponse<K>`, and `COMMANDS`.
- Re-export from `index.ts`.
- Re-run contracts test; it must pass.

## Task 3 — Write failing invoke API test

Files: `apps/desktop/src/lib/invoke.test.ts`

- Replace calls from `invoke("cmd", Schema, args)` to new `invoke("cmd", args)`
  / `invoke("cmd")`.
- Add a type-level test (compile-time via `tsc`/Vitest typecheck if available)
  or a simple runtime test proving invalid command names are rejected by the
  exported type: this may be a `@ts-expect-error` line in a `.test.ts` file.
- Test that native errors still become `CommandInvocationError` with safe code.
- Run `pnpm --filter @mglaroute/desktop test -- lib/invoke.test.ts`; fail until
  invoke is migrated.

## Task 4 — Implement typed invoke wrapper

Files: `apps/desktop/src/lib/invoke.ts`

- Import `COMMANDS`, `CommandName`, `CommandArgs`, `CommandResponse` from
  `@mglaroute/contracts`.
- Signature:
  `invoke<K extends CommandName>(command: K, ...args: CommandArgs<K> extends EmptyArgsShape ? [] : [CommandArgs<K>]): Promise<CommandResponse<K>>`
- Implementation:
  - derive `argsPayload = args[0]`;
  - `tauriInvoke(command, argsPayload)`;
  - parse with `COMMANDS[command].response`;
  - same `CommandInvocationError` / `SAFE_CODES` behavior.
- If tests need arbitrary schema injection, export a clearly named
  `invokeWithSchemas` from this module for tests only; no production use.
- Run invoke tests; pass.

## Task 5 — Migrate production call sites

Files: all files listed by grep `invoke\("..."` under `apps/desktop/src`.

- Mechanically change:
  - `invoke("cmd", Schema)` → `invoke("cmd")`
  - `invoke("cmd", Schema, args)` → `invoke("cmd", args)`
- Remove now-unused schema imports and `z` imports where possible.
- Preserve behavior: optimistic UI, catches, notices, state updates.
- Run TypeScript check/test; fix any arg schema mismatches revealed by compiler.

## Task 6 — Verify

Commands:

- `pnpm --filter @mglaroute/contracts test`
- `pnpm --filter @mglaroute/desktop test`
- `pnpm test`
- `NX_DAEMON=false pnpm build`
- `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml` with test-only
  `TAURI_CONFIG` if local binary validation is needed.
- `desloppify next` should no longer list `stringly_typed_command_surface`.

## Task 7 — Resolve desloppify item

Run:

```
desloppify plan resolve "review::.::holistic::api_surface_coherence::stringly_typed_command_surface" \
  --note "Added shared COMMANDS registry with typed args/results; migrated invoke and call sites." \
  --confirm
```

Confirm queue and score via `desloppify status --json`.
