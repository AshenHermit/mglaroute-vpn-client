// Launch a built Tauri binary and assert it survives startup.
//
// Catches the class of bug where a panic during plugin/config init kills the
// process before any window appears — the installed app then "does nothing"
// and writes no logs, which neither `cargo test` nor `pnpm test` observes.
//
// A Windows release build sets `windows_subsystem = "windows"`, so there is
// no console and no stdout to capture. Process liveness is the only signal.

import { spawn } from "node:child_process";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { resolve } from "node:path";

const exePath = resolve(process.argv[2] ?? process.env.SMOKE_EXE ?? "");
const timeoutMs = Number(process.env.SMOKE_TIMEOUT_MS ?? 10000);
const pollMs = 250;

if (!exePath || !existsSync(exePath)) {
  console.error(`smoke-startup: executable not found: ${exePath || "(no path)"}`);
  process.exit(1);
}

console.log(`smoke-startup: launching ${exePath}`);
const proc = spawn(exePath, [], { stdio: "ignore" });

let exited = null;
proc.once("exit", (code, signal) => {
  exited = { code, signal };
});

const deadline = Date.now() + timeoutMs;
while (Date.now() < deadline) {
  if (exited) {
    console.error(
      `smoke-startup: process exited during startup (code=${exited.code} signal=${exited.signal ?? "none"})`,
    );
    process.exit(1);
  }
  await new Promise((r) => setTimeout(r, pollMs));
}

// Alive past the window: startup init succeeded. Kill the whole tree — the
// app spawns tokio workers, and proc.kill() alone orphans them on Windows.
if (process.platform === "win32") {
  try {
    execFileSync("taskkill", ["/pid", String(proc.pid), "/t", "/f"], { stdio: "ignore" });
  } catch {
    // Already gone, or no permission. Nothing to reap.
  }
} else {
  proc.kill("SIGKILL");
}

console.log(`smoke-startup: alive after ${timeoutMs}ms — startup OK`);
process.exit(0);
