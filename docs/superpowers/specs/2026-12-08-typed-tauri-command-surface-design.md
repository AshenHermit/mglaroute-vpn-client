# Typed Tauri command surface — design

Date: 2026-12-08
Status: accepted

## Problem

`apps/desktop/src/lib/invoke.ts` currently accepts any `command: string`, any
`args?: InvokeArgs`, and any response `ZodType<T>`. Call sites are literal today,
but nothing prevents command/args/schema drift except runtime parsing. Rust has
`COMMAND_NAMES` in `apps/desktop/src-tauri/src/lib.rs`, generated from the same
macro as `invoke_handler`, but that list is Rust-only and tested only in Rust.
The frontend needs the same closed command identity at compile time.

## Goal

Make a Tauri command name determine its argument shape and response type, so a
call site cannot pair a valid command with another command's args or schema.
Keep payload validation secret-free: errors must still name only a whitelisted
code plus the command name.

## Non-goals

- No change to Rust command implementations, IPC payload shapes, or permissions.
- No generated Rust/TS bridge from source code; the shared contract remains
  hand-maintained, like existing Zod schemas.
- No removal of Zod response validation. A native build can still return
  malformed data.
- No generic public escape hatch for production code.

## Design

1. Add a shared command registry in `packages/contracts/src`:
   - one `COMMANDS` const object mapping command name → `{ args, response }`
     Zod schemas;
   - `CommandName` union from its keys;
   - `CommandArgs<K>` and `CommandResponse<K>` inferred from those schemas;
   - export it from `packages/contracts/src/index.ts`.
   - `args` uses a shared empty-object schema for commands with no arguments.
2. Replace the public `invoke<T>(command, schema, args)` in
   `apps/desktop/src/lib/invoke.ts` with:
   ```ts
   invoke<K extends CommandName>(
     command: K,
     ...args: CommandArgs<K> extends EmptyArgs ? [] : [CommandArgs<K>]
   ): Promise<CommandResponse<K>>
   ```
   Implementation parses IPC result with `COMMANDS[command].response`, keeping
   the existing `CommandInvocationError` and `SAFE_CODES` behavior.
3. Migrate all production call sites from
   `invoke("cmd", Schema, args)` to `invoke("cmd", args)` / `invoke("cmd")`.
   Remove explicit response schema imports only where no longer used.
4. Tests may exercise the error path through a private
   `invokeWithSchemas(command, responseSchema, args)` helper in the same module,
   exported under a clearly test-only name only if needed. No production call
   site may pass a dynamic schema.
5. Keep the Rust `COMMAND_NAMES` test. Add a TypeScript contract test that
   asserts the `COMMANDS` key set matches the frontend command names used by
   production code and the documented Rust list; this catches one-sided drift.

## Risks

- Registry must include all 37 Rust command names, including Android-only/plugin
  commands exposed through the same frontend surface. Missing one breaks
  compile; that is desired.
- Zod schemas for args need to mirror Rust serde shapes exactly. Existing
  `SettingsPatchSchema`, `SubscriptionSchema`, etc. already cover most args.
  Simple scalar/ID args get small object schemas in the registry.
- Generic test helpers can weaken guarantees if exported broadly; keep private
  or test-only.

## Verification

- `pnpm test` (Nx projects + vitest) green.
- `pnpm build` green with `NX_DAEMON=false`.
- `cargo test` unaffected except existing command-surface test still passes.
- `desloppify next` no longer reports `stringly_typed_command_surface`; resolve
  with concrete note and attestation after verification.
