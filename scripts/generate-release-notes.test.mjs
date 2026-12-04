import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { execFileSync } from "node:child_process";
import { describe, it } from "vitest";

// Runs the shell generator in a throwaway git repo so the notes format is
// covered without depending on the real repo history.
function makeRepo() {
  const dir = mkdtempSync(join(tmpdir(), "release-notes-"));
  const git = (...args) =>
    execFileSync("git", args, { cwd: dir, encoding: "utf8" });
  git("init", "-q");
  git("config", "user.email", "test@example.com");
  git("config", "user.name", "Test");
  git("commit", "--allow-empty", "-q", "-m", "chore: init");
  git("tag", "v1.0.0");
  git("commit", "--allow-empty", "-q", "-m", "feat: shiny thing");
  git("commit", "--allow-empty", "-q", "-m", "fix: broken thing");
  git("tag", "v1.1.0");
  return dir;
}

describe("generate-release-notes.sh", () => {
  it("lists commits since the previous tag", () => {
    const dir = makeRepo();
    const script = join(process.cwd(), "scripts", "generate-release-notes.sh");
    execFileSync("bash", [script, "v1.1.0"], { cwd: dir });
    const notes = readFileSync(join(dir, "release-notes.md"), "utf8");
    assert.match(notes, /# Release v1\.1\.0/);
    assert.match(notes, /Changes since v1\.0\.0/);
    assert.match(notes, /feat: shiny thing/);
    assert.match(notes, /fix: broken thing/);
  });

  it("reports build status and flags missing platforms", () => {
    const dir = makeRepo();
    writeFileSync(join(dir, "build-status-windows.txt"), "windows ok v1.1.0");
    const script = join(process.cwd(), "scripts", "generate-release-notes.sh");
    execFileSync("bash", [script, "v1.1.0"], { cwd: dir });
    const notes = readFileSync(join(dir, "release-notes.md"), "utf8");
    assert.match(notes, /## Build Status/);
    assert.match(notes, /Windows: windows ok v1\.1\.0/);
    assert.match(notes, /Linux: \[MISSING\]/);
  });
});
