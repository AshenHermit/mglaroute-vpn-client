import assert from "node:assert/strict";
import { existsSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { describe, it } from "vitest";

// The AppImage must be built on ubuntu:22.04: linuxdeploy bundles the host GTK
// stack but leaves libharfbuzz to the system, so a newer base system ships a
// pango that is missing symbols on Ubuntu 22.04. These checks pin the
// container wiring that keeps that guarantee.
function read(relative) {
  const path = join(process.cwd(), relative);
  return existsSync(path) ? readFileSync(path, "utf8") : "";
}

const dockerfile = read("docker/appimage/Dockerfile");
const outer = read("scripts/appimage-build.sh");
const inner = read("scripts/appimage-build-inner.sh");

describe("appimage build container", () => {
  it("builds on ubuntu 22.04, the oldest base with webkit2gtk-4.1", () => {
    assert.match(dockerfile, /^FROM ubuntu:22\.04/m);
    assert.match(dockerfile, /libwebkit2gtk-4\.1-dev/);
    assert.match(dockerfile, /libayatana-appindicator3-dev/);
    assert.match(dockerfile, /librsvg2-dev/);
    assert.match(dockerfile, /libgtk-3-dev/);
  });

  it("installs the tooling the bundler shells out to", () => {
    // linuxdeploy-plugin-appimage fails without `file`; the GUI smoke needs xvfb.
    assert.match(dockerfile, /\bfile\b/);
    assert.match(dockerfile, /xvfb/);
    assert.match(dockerfile, /nodejs|node 22/i);
    // No hard-pinned pnpm major: corepack resolves the version declared in
    // package.json (packageManager). A pinned major breaks `pnpm install`
    // the moment packageManager moves, exactly like pnpm/action-setup in CI.
    assert.match(dockerfile, /corepack enable/);
    assert.doesNotMatch(dockerfile, /pnpm@\d/);
  });

  it("mounts the repo, the fetched binaries and the output directory", () => {
    assert.match(outer, /-v "\$repo:\/work"/);
    assert.match(outer, /-v "\$binaries:\/binaries:ro"/);
    assert.match(outer, /-v "\$out:\/out"/);
    assert.match(outer, /pnpm binaries:fetch:linux/);
  });

  it("smoke-tests the bundle inside the target distro before publishing it", () => {
    // A bundle whose pango needs a newer harfbuzz must fail here, not for users.
    assert.match(inner, /tauri build --bundles appimage/);
    assert.match(inner, /smoke-startup\.mjs/);
    assert.match(inner, /xvfb-run/);
    assert.match(inner, /\/out\/release\/bundle\/appimage/);
    assert.doesNotMatch(inner, /installer:build|binaries:fetch/, "no self-recursion");
  });

  it("keeps the docker build context small", () => {
    const ignore = read(".dockerignore");
    for (const entry of ["node_modules/", "target/", ".git/"]) {
      assert.ok(ignore.includes(entry), `.dockerignore must exclude ${entry}`);
    }
  });

  it("ships executable shell scripts", () => {
    // The assertions are about what git records, not the local filesystem: on
    // Windows the checkout has no executable bit even for a 100755 blob, so
    // `stat` there says 0666 and the check would fail on a correct repo.
    if (process.platform === "win32") {
      return;
    }
    for (const script of ["scripts/appimage-build.sh", "scripts/appimage-build-inner.sh"]) {
      const mode = statSync(join(process.cwd(), script)).mode;
      assert.ok(mode & 0o111, `${script} must be executable`);
    }
  });

  it("runs the build scripts with bash, never via node or sh", () => {
    // Keeps the chain independent of the executable bit in any checkout.
    for (const script of ["scripts/appimage-build.sh", "scripts/appimage-build-inner.sh"]) {
      assert.match(read(script), /^#!\/usr\/bin\/env bash/m);
    }
  });

  it("pins unix line endings for the build scripts", () => {
    // Windows runners lose the executable bit; eol=lf keeps the scripts usable
    // in bash and documents the intent next to the mode check above.
    const attrs = read(".gitattributes");
    assert.match(attrs, /^\*\.sh text eol=lf$/m);
    assert.match(attrs, /^scripts\/appimage-build\.sh text eol=lf$/m);
    assert.match(attrs, /^scripts\/appimage-build-inner\.sh text eol=lf$/m);
  });
});
