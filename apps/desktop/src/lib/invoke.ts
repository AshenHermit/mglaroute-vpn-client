import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { COMMANDS, type CommandArgs, type CommandName, type CommandResponse, type EmptyArgs } from "@mglaroute/contracts";
import type { ZodType } from "zod";

/** Safe, secret-free codes mirrored from Rust `CommandError`. */
const SAFE_CODES = [
  "busy", // legacy code kept for older native builds
  "connection_busy",
  "probe_busy",
  "mutation_busy",
  "not_found",
  "invalid_input",
  "storage",
  "fetch",
  "core",
  "port_in_use",
  "proxy",
  "probe",
  "unsupported",
  "update_busy",
  "update",
] as const;

export type CommandErrorCode = (typeof SAFE_CODES)[number];

export class CommandInvocationError extends Error {
  readonly command: string;
  readonly code: CommandErrorCode | null;

  constructor(command: string, code: CommandErrorCode | null) {
    super(`Tauri command "${command}" failed`);
    this.name = "CommandInvocationError";
    this.command = command;
    this.code = code;
  }
}

/** Extract only whitelisted Rust error codes; never forward native error text. */
export function commandErrorCode(error: unknown): CommandErrorCode | null {
  if (error instanceof CommandInvocationError) return error.code;
  if (typeof error === "string" && SAFE_CODES.includes(error as CommandErrorCode)) {
    return error as CommandErrorCode;
  }
  if (error && typeof error === "object") {
    for (const code of SAFE_CODES) {
      if (code in error && (error as Record<string, unknown>)[code] === null) {
        return code;
      }
    }
  }
  return null;
}

/** Test-only escape hatch; production call sites must use typed `invoke`. */
async function invokeWithSchemas<T>(
  command: string,
  schema: ZodType<T>,
  args?: Record<string, unknown>,
): Promise<T> {
  let result: unknown;
  try {
    result = await tauriInvoke(command, args);
  } catch (error) {
    throw new CommandInvocationError(command, commandErrorCode(error));
  }

  const parsed = schema.safeParse(result);
  if (!parsed.success) {
    throw new CommandInvocationError(command, null);
  }
  return parsed.data;
}

/**
 * Invoke a Tauri command with args and a response schema selected by the
 * command name. Errors name only the command and a whitelisted code: payloads
 * may carry subscription URLs or secrets.
 */
export function invoke<K extends CommandName>(
  command: K,
  ...args: CommandArgs<K> extends EmptyArgs ? [] : [CommandArgs<K>]
): Promise<CommandResponse<K>> {
  const schema = COMMANDS[command].response;
  return invokeWithSchemas(
    command,
    schema as unknown as ZodType<CommandResponse<K>>,
    args[0],
  );
}
