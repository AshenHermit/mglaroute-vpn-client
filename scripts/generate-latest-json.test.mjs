import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { execFileSync } from "node:child_process";
import { describe, it } from "vitest";

function run(dir, ...args) {
  return execFileSync(
    process.execPath,
    [join(process.cwd(), "scripts", "generate-latest-json.mjs"), ...args],
    { cwd: process.cwd(), encoding: "utf8" },
  );
}

function readManifest(dir) {
  return JSON.parse(readFileSync(join(dir, "latest.json"), "utf8"));
}

describe("generate-latest-json.mjs", () => {
  it("writes latest.json into the given artifact directory", () => {
    const dir = mkdtempSync(join(tmpdir(), "latest-json-"));
    writeFileSync(join(dir, "mglaroute_0.2.5_x64-setup.exe"), "");
    writeFileSync(join(dir, "mglaroute_0.2.5_x64-setup.exe.sig"), "sig-win\n");
    writeFileSync(join(dir, "mglaroute_0.2.5_amd64.AppImage.tar.gz"), "");
    writeFileSync(join(dir, "mglaroute_0.2.5_amd64.AppImage.tar.gz.sig"), "sig-linux\n");

    run(dir, "0.2.5", "v0.2.5", "AshenHermit/mglaroute-vpn-client", dir);

    const manifest = readManifest(dir);
    assert.equal(manifest.version, "0.2.5");
    assert.equal(manifest.platforms["windows-x86_64"].signature, "sig-win");
    assert.equal(manifest.platforms["linux-x86_64"].signature, "sig-linux");
    assert.match(
      manifest.platforms["windows-x86_64"].url,
      /releases\/download\/v0\.2\.5\/mglaroute_0\.2\.5_x64-setup\.exe$/,
    );
  });

  it("fails when no signed bundles exist", () => {
    const dir = mkdtempSync(join(tmpdir(), "latest-json-"));
    assert.throws(() =>
      run(dir, "0.2.5", "v0.2.5", "AshenHermit/mglaroute-vpn-client", dir),
    );
  });
});
