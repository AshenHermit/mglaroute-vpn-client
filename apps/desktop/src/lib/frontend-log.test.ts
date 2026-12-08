import { beforeEach, describe, expect, it, vi } from "vitest";

const { logInvoke } = vi.hoisted(() => ({
  logInvoke: vi.fn(async (_command?: string, _payload?: unknown) => {}),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: logInvoke }));

import { CommandInvocationError } from "./invoke";
import { installFrontendErrorLogging, sanitizeFrontendError } from "./frontend-log";

function loggedMessage(index: number): string {
  const payload = logInvoke.mock.calls[index]?.[1] as { message?: string } | undefined;
  return payload?.message ?? "";
}

describe("sanitizeFrontendError", () => {
  it("removes URLs, credentials, query strings and absolute paths", () => {
    const summary = sanitizeFrontendError(
      new Error("failed https://user:secret@example.test/sub?q=1 at C:\\Users\\x\\app.js"),
    );
    expect(summary).not.toContain("https://");
    expect(summary).not.toContain("secret");
    expect(summary).not.toContain("C:\\");
    expect(summary).not.toContain("?q=1");
  });

  it("keeps a plain ampersand in ordinary text while stripping query separators", () => {
    const summary = sanitizeFrontendError(
      new Error("connect failed for A&B; retry /path?token=abc"),
    );
    expect(summary).toContain("A&B");
    expect(summary).not.toContain("token=abc");
  });

  it("redacts bare credential assignments and POSIX absolute paths", () => {
    const summary = sanitizeFrontendError(
      new Error("token=abc123 authorization: Bearer xyz /home/user/app.js"),
    );
    expect(summary).not.toContain("abc123");
    expect(summary).not.toContain("Bearer");
    expect(summary).not.toContain("/home/user");
  });

  it("keeps at most three stack frames", () => {
    const value = new Error("boom");
    value.stack = [
      "Error: boom",
      "at first (app.js:1:1)",
      "at second (app.js:2:2)",
      "at third (app.js:3:3)",
      "at fourth (app.js:4:4)",
      "at fifth (app.js:5:5)",
    ].join("\n");
    const summary = sanitizeFrontendError(value);
    expect(summary).toContain("first");
    expect(summary).toContain("third");
    expect(summary).not.toContain("fourth");
    expect(summary).not.toContain("fifth");
  });

  it("reports a command error by command and whitelisted code", () => {
    const summary = sanitizeFrontendError(new CommandInvocationError("probe_run", "probe_busy"));
    expect(summary).toContain("probe_run");
    expect(summary).toContain("probe_busy");
  });
});

describe("installFrontendErrorLogging", () => {
  beforeEach(() => {
    logInvoke.mockClear();
  });

  it("logs sanitized text for window.onerror and unhandledrejection", () => {
    installFrontendErrorLogging();

    window.onerror?.(
      "failed https://user:secret@example.test/sub",
      "https://example.test/app.js",
      1,
      1,
      new Error("failed https://user:secret@example.test/sub"),
    );
    const rejection = new Event("unhandledrejection") as Event & { reason: unknown };
    rejection.reason = new Error("reject https://user:secret@example.test/sub?q=1");
    window.dispatchEvent(rejection);

    expect(logInvoke).toHaveBeenCalledTimes(2);
    expect(logInvoke.mock.calls[0]?.[0]).toBe("plugin:log|log");
    for (let index = 0; index < logInvoke.mock.calls.length; index += 1) {
      const message = loggedMessage(index);
      expect(message).not.toContain("https://");
      expect(message).not.toContain("secret");
      expect(message).not.toContain("?q=1");
    }
  });
});
