import { invoke } from "@tauri-apps/api/core";

import { CommandInvocationError } from "./invoke";

/** Stable command and payload of `tauri-plugin-log` (guest API level 5 = error). */
const LOG_COMMAND = "plugin:log|log";
const ERROR_LEVEL = 5;
const MAX_STACK_FRAMES = 3;

let installed = false;

/** Strip anything that can carry a URL, credential, query value or absolute path. */
function sanitizeLine(line: string): string {
  return line
    .replace(/[A-Za-z][A-Za-z0-9+.-]*:\/\/[^\s)'"]+/g, "[url]")
    .replace(/[?][^\s#]+/g, "")
    .replace(/&[^\s#=]+=[^\s#]+/g, "")
    .replace(
      /(?:token|authorization|api[_-]?key|password|secret)\s*[:=]\s*(?:Bearer\s+)?[^\s,;)"']+/gi,
      "[redacted]",
    )
    .replace(/[A-Za-z]:\\[^\s)'"]+/g, "[path]")
    .replace(/(?:\/home\/|\/Users\/|\/var\/|\/tmp\/)[^\s)'"]+/g, "[path]")
    .trim();
}

/** Build a short, secret-free summary plus up to three sanitized stack frames. */
export function sanitizeFrontendError(value: unknown): string {
  if (value instanceof CommandInvocationError) {
    return `command=${value.command} code=${value.code ?? "unknown"}`;
  }

  const error = value instanceof Error ? value : new Error(typeof value === "string" ? value : "unknown error");
  const message = sanitizeLine((error.message || String(value)).split(/\r?\n/)[0] ?? "");
  const frames = (error.stack ?? "")
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line.startsWith("at "))
    .slice(0, MAX_STACK_FRAMES)
    .map(sanitizeLine);

  return [`${error.name}: ${message}`, ...frames].join(" | ");
}

/** Send a sanitized summary to the native log at error level. Best effort. */
export function logFrontendError(value: unknown): void {
  void invoke(LOG_COMMAND, {
    level: ERROR_LEVEL,
    message: sanitizeFrontendError(value),
  }).catch(() => {
    // Logging must never break the UI; the native side owns the fallback.
  });
}

/** Register global crash listeners once, even under React StrictMode. */
export function installFrontendErrorLogging(): void {
  if (installed) return;
  installed = true;

  window.onerror = (message, _source, _lineno, _colno, error) => {
    logFrontendError(error ?? message);
    return false;
  };
  window.addEventListener("unhandledrejection", (event) => {
    logFrontendError(event.reason);
  });
}
