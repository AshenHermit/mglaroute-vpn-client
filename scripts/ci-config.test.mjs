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
    assert.equal(workflow.match(/timeout-minutes:/g)?.length ?? 0, 4);
  });
});

describe("Android CI compile gate", () => {
  it("defines a check-android job on ubuntu with JDK 17", () => {
    assert.match(workflow, /^\s{2}check-android:\s*$/m);
    assert.match(workflow, /runs-on:\s*ubuntu-latest/);
    assert.match(workflow, /uses:\s*actions\/setup-java@v4/);
    assert.match(workflow, /java-version:\s*["']?17["']?/);
  });

  it("sets up the Android SDK and NDK with the LLVM bin on PATH", () => {
    assert.match(workflow, /uses:\s*android-actions\/setup-android@v4/);
    assert.match(workflow, /packages:\s*["']?platform-tools["']?/);
    assert.match(workflow, /uses:\s*nttld\/setup-ndk@v1/);
    assert.match(workflow, /ndk-version:/);
    assert.match(workflow, /toolchains\/llvm\/prebuilt\/linux-x86_64\/bin/);
    assert.match(workflow, /GITHUB_PATH/);
  });

  it("adds all four Android Rust targets", () => {
    for (const target of [
      "aarch64-linux-android",
      "armv7-linux-androideabi",
      "i686-linux-android",
      "x86_64-linux-android",
    ]) {
      assert.match(workflow, new RegExp(target));
    }
  });

  it("runs cargo check for every Android target with the test-only config override", () => {
    assert.match(workflow, /TAURI_CONFIG:\s*["']\{"bundle":\{"externalBin":\[\],"resources":\[\]\}\}["']/);
    for (const target of [
      "aarch64-linux-android",
      "armv7-linux-androideabi",
      "i686-linux-android",
      "x86_64-linux-android",
    ]) {
      assert.match(
        workflow,
        new RegExp(
          `cargo check --manifest-path apps/desktop/src-tauri/Cargo.toml --target ${target}`,
        ),
      );
    }
  });

  it("installs dependencies with pnpm and does not build APKs or fetch binaries in CI", () => {
    assert.match(workflow, /pnpm install --frozen-lockfile/);
    assert.doesNotMatch(workflow, /tauri android build/);
    assert.doesNotMatch(workflow, /binaries:fetch/);
  });

  it("lets the pnpm action read the version from package.json, never a pinned major", () => {
    // A hardcoded `version: <major>` makes pnpm/action-setup fail with
    // ERR_PNPM_BAD_PM_VERSION as soon as packageManager moves. One source.
    assert.match(workflow, /uses:\s*pnpm\/action-setup@v4/);
    assert.doesNotMatch(workflow, /action-setup[\s\S]{0,80}version:\s*9/);
  });
});

describe("Linux CI prerequisites", () => {
  it("installs the Tauri GTK/WebKit stack on ubuntu", () => {
    assert.match(workflow, /libwebkit2gtk-4\.1-dev/);
    assert.match(workflow, /libayatana-appindicator3-dev/);
    assert.match(workflow, /librsvg2-dev/);
    assert.match(workflow, /if:\s*matrix\.os == 'ubuntu-22\.04'/);
    assert.equal(workflow.match(/if:\s*matrix\.os == 'ubuntu-22\.04'/g)?.length ?? 0, 2);
  });
});

describe("Smoke boot job", () => {
  it("runs the smoke binary path per platform", () => {
    assert.match(workflow, /xvfb-run -a node scripts\/smoke-startup\.mjs/);
    assert.match(workflow, /mglaroute-client\.exe/);
  });
});
