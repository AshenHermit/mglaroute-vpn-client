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
  git("commit", "--allow-empty", "-q", "-m", "fix(api): broken thing");
  git("commit", "--allow-empty", "-q", "-m", "docs: document it");
  git("commit", "--allow-empty", "-q", "-m", "random unstructured commit");
  git("tag", "v1.1.0");
  return dir;
}

function generate(dir, tag, ...extra) {
  const script = join(process.cwd(), "scripts", "generate-release-notes.sh");
  execFileSync("bash", [script, tag, ...extra], { cwd: dir });
  return readFileSync(join(dir, "release-notes.md"), "utf8");
}

describe("generate-release-notes.sh", () => {
  it("groups commits by Conventional Commit type with clickable links", () => {
    const dir = makeRepo();
    const notes = generate(dir, "v1.1.0", "AshenHermit/mglaroute-vpn-client");
    assert.match(notes, /## Release v1\.1\.0/);
    assert.match(notes, /Comparing \[v1\.0\.0\.\.\.v1\.1\.0\]/);
    assert.match(notes, /### New Features/);
    assert.match(notes, /### Bug Fixes/);
    assert.match(notes, /### Documentation/);
    assert.match(notes, /### Other Changes/);
    assert.match(notes, /feat: shiny thing \(\[\w+\]\(https:\/\/github\.com\/AshenHermit\/mglaroute-vpn-client\/commit\/\w+ "feat: shiny thing"\)\)/);
    assert.match(notes, /random unstructured commit/);
  });

  it("flags pre-release tags with a banner", () => {
    const dir = makeRepo();
    const notes = generate(dir, "v1.1.0", "AshenHermit/mglaroute-vpn-client");
    assert.doesNotMatch(notes, /This is a pre-release/);

    const git = (...args) => execFileSync("git", args, { cwd: dir, encoding: "utf8" });
    git("commit", "--allow-empty", "-q", "-m", "feat: next thing");
    git("tag", "v1.2.0-next.1");
    const pre = generate(dir, "v1.2.0-next.1", "AshenHermit/mglaroute-vpn-client");
    assert.match(pre, /## Pre-release v1\.2\.0-next\.1/);
    assert.match(pre, /This is a pre-release/);
  });

  it("reports build status and flags missing platforms", () => {
    const dir = makeRepo();
    writeFileSync(join(dir, "build-status-windows.txt"), "windows ok v1.1.0");
    const notes = generate(dir, "v1.1.0", "AshenHermit/mglaroute-vpn-client");
    assert.match(notes, /## Build Status/);
    assert.match(notes, /Windows: windows ok v1\.1\.0/);
    assert.match(notes, /Linux: \[MISSING\]/);
  });
});
