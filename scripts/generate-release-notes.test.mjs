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
  const { env } = extra.length && typeof extra[extra.length - 1] === "object"
    ? extra.pop()
    : { env: process.env };
  execFileSync("bash", [script, tag, ...extra], { cwd: dir, env });
  return readFileSync(join(dir, "release-notes.md"), "utf8");
}

// Creates a stub `gh` on PATH that echoes a fixed PR title for `pr view`.
function stubGh(titleByNumber) {
  const bin = mkdtempSync(join(tmpdir(), "gh-stub-"));
  writeFileSync(join(bin, "titles.json"), JSON.stringify(titleByNumber));
  writeFileSync(
    join(bin, "gh"),
    `#!/usr/bin/env bash
if [ "$1" = "pr" ] && [ "$2" = "view" ]; then
  node -e "const fs=require('fs');const m=JSON.parse(fs.readFileSync(process.argv[1],'utf8'));process.stdout.write(m[process.argv[2]]||'')" "$GH_TITLES" "$3"
  exit 0
fi
exit 1
`,
    { mode: 0o755 },
  );
  return {
    bin,
    env: { ...process.env, PATH: `${bin}:${process.env.PATH}`, GH_TITLES: join(bin, "titles.json") },
  };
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
    assert.match(notes, /Android: \[MISSING\]/);
  });

  it("renders test/ci/build commits under Chores & Internals", () => {
    const dir = makeRepo();
    const git = (...args) => execFileSync("git", args, { cwd: dir, encoding: "utf8" });
    git("commit", "--allow-empty", "-q", "-m", "test: cover it");
    git("commit", "--allow-empty", "-q", "-m", "ci: tweak workflow");
    git("tag", "v1.2.0");
    const notes = generate(dir, "v1.2.0", "AshenHermit/mglaroute-vpn-client");
    assert.match(notes, /### Chores & Internals/);
    assert.match(notes, /test: cover it/);
    assert.match(notes, /ci: tweak workflow/);
  });

  it("lists merged pull requests with their titles", () => {
    const dir = makeRepo();
    const git = (...args) => execFileSync("git", args, { cwd: dir, encoding: "utf8" });
    git("checkout", "-q", "-b", "feature");
    git("commit", "--allow-empty", "-q", "-m", "feat: pr work");
    git("checkout", "-q", "master");
    try { git("checkout", "-q", "main"); } catch { /* already main/master */ }
    git("merge", "--no-ff", "-q", "feature", "-m", "Merge pull request #42 from AshenHermit/feature");
    git("tag", "v1.2.0");
    const { env } = stubGh({ 42: "Add the shiny feature" });
    const notes = generate(dir, "v1.2.0", "AshenHermit/mglaroute-vpn-client", { env });
    assert.match(notes, /### Pull Requests/);
    assert.match(notes, /- #42: Add the shiny feature \(\[#42\]\(https:\/\/github\.com\/AshenHermit\/mglaroute-vpn-client\/pull\/42\)\)/);
  });

  it("falls back to a bare PR reference when gh has no title", () => {
    const dir = makeRepo();
    const git = (...args) => execFileSync("git", args, { cwd: dir, encoding: "utf8" });
    git("checkout", "-q", "-b", "feature");
    git("commit", "--allow-empty", "-q", "-m", "feat: pr work");
    git("checkout", "-q", "master");
    try { git("checkout", "-q", "main"); } catch { /* already main/master */ }
    git("merge", "--no-ff", "-q", "feature", "-m", "Merge pull request #43 from AshenHermit/feature");
    git("tag", "v1.2.0");
    const { env } = stubGh({});
    const notes = generate(dir, "v1.2.0", "AshenHermit/mglaroute-vpn-client", { env });
    assert.match(notes, /- #43 \(\[#43\]\(https:\/\/github\.com\/AshenHermit\/mglaroute-vpn-client\/pull\/43\)\)/);
  });

  it("supports an explicit end ref for range previews", () => {
    const dir = makeRepo();
    const git = (...args) => execFileSync("git", args, { cwd: dir, encoding: "utf8" });
    const branch = git("rev-parse", "--abbrev-ref", "HEAD").trim();
    git("commit", "--allow-empty", "-q", "-m", "feat: after tag");
    const notes = generate(dir, "v1.1.0", "AshenHermit/mglaroute-vpn-client", branch);
    assert.match(notes, /## Release v1\.1\.0 → /);
    assert.match(notes, /feat: after tag/);
    // Explicit end ref compares tag..end_ref (not previous tag..end_ref).
    assert.match(notes, /Comparing \[v1\.1\.0\.\.\./);
  });
});
