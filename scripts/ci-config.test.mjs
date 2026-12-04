import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, it } from "vitest";

// Vitest runs with the repo root as cwd. Missing file becomes an empty string
// so assertions fail with a clear message instead of ENOENT.
const workflowPath = join(process.cwd(), ".github/workflows/ci.yml");
const workflow = existsSync(workflowPath) ? readFileSync(workflowPath, "utf8") : "";

describe("CI workflow hardening", () => {
  it("grants only read access to repository contents", () => {
    assert.match(workflow, /^permissions:\s*$/m);
    assert.match(workflow, /^\s{2}contents:\s*read\s*$/m);
    assert.doesNotMatch(workflow, /contents:\s*write/);
  });

  it("bounds every job with an explicit timeout", () => {
    assert.match(workflow, /^\s{4}timeout-minutes:\s*15\s*$/m);
    assert.match(workflow, /^\s{4}timeout-minutes:\s*25\s*$/m);
    assert.match(workflow, /^\s{4}timeout-minutes:\s*30\s*$/m);
    assert.equal(workflow.match(/timeout-minutes:/g)?.length ?? 0, 3);
  });

  it("runs a smoke job that boots the release binary", () => {
    assert.match(workflow, /^ {2}smoke-release:\s*$/m);
    assert.match(workflow, /scripts\/smoke-startup\.mjs/);
  });

  it("runs the matrix on windows and linux", () => {
    assert.match(workflow, /os:\s*\[\s*windows-latest,\s*ubuntu-22\.04\s*\]/);
    assert.equal(workflow.match(/os:\s*\[\s*windows-latest/g)?.length ?? 0, 3);
    assert.equal(workflow.match(/runs-on:\s*\$\{\{\s*matrix\.os\s*\}\}/g)?.length ?? 0, 3);
  });

  it("installs tauri system dependencies on linux", () => {
    assert.match(workflow, /libwebkit2gtk-4\.1-dev/);
    assert.match(workflow, /libayatana-appindicator3-dev/);
    assert.match(workflow, /librsvg2-dev/);
    assert.match(workflow, /if:\s*matrix\.os == 'ubuntu-22\.04'/);
    assert.equal(workflow.match(/if:\s*matrix\.os == 'ubuntu-22\.04'/g)?.length ?? 0, 2);
  });

  it("runs the smoke binary path per platform", () => {
    assert.match(workflow, /xvfb-run -a node scripts\/smoke-startup\.mjs/);
    assert.match(workflow, /mglaroute-client\.exe/);
  });
});
