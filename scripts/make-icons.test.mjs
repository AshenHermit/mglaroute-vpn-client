import { mkdtempSync, mkdirSync, writeFileSync, existsSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { DEFAULT_PROJECT_ROOT, runGenerateIcons } from "./make-icons.mjs";

const tempDirs = [];

function makeTempDir() {
  const dir = mkdtempSync(join(tmpdir(), "mglaroute-icon-test-"));
  tempDirs.push(dir);
  return dir;
}

function png(width, height) {
  const buf = Buffer.alloc(33);
  buf.writeUInt32BE(0x89504e47, 0);
  buf.writeUInt16BE(0x0d0a, 4);
  buf.writeUInt8(0x1a, 6);
  buf.writeUInt8(0x0a, 7);
  buf.writeUInt32BE(13, 8);
  buf.write("IHDR", 12);
  buf.writeUInt32BE(width, 16);
  buf.writeUInt32BE(height, 20);
  return buf;
}

function writeSource(root, width = 1024, height = 1024) {
  const source = join(root, "source.png");
  writeFileSync(source, png(width, height));
  return source;
}

function makeRunner(fake = () => {}) {
  const calls = [];
  return {
    calls,
    runner({ command, args, cwd }) {
      calls.push({ command, args, cwd });
      const out = args[args.indexOf("-o") + 1].replace(/^"|"$/g, "");
      mkdirSync(join(out, "android"), { recursive: true });
      mkdirSync(join(out, "ios"), { recursive: true });
      for (const name of ["32x32.png", "128x128.png", "128x128@2x.png", "icon.png", "icon.ico", "64x64.png", "icon.icns", "StoreLogo.png", "Square44x44Logo.png"]) {
        writeFileSync(join(out, name), `fake ${name}`);
      }
      writeFileSync(join(out, "android", "ic_launcher.png"), "fake android");
      writeFileSync(join(out, "ios", "AppIcon.png"), "fake ios");
      fake({ command, args, cwd });
      return { status: 0, stdout: "", stderr: "" };
    },
  };
}

afterEach(() => {
  while (tempDirs.length) rmSync(tempDirs.pop(), { recursive: true, force: true });
});

describe("runGenerateIcons", () => {
  it("rejects missing source without writing outputs", async () => {
    const root = makeTempDir();
    const projectRoot = join(root, "project");
    mkdirSync(projectRoot);
    const { runner } = makeRunner();
    await expect(runGenerateIcons({
      sourcePath: join(root, "missing.png"),
      projectRoot,
      runner,
    })).rejects.toThrow(/ENOENT|Cannot read|source/i);
    expect(existsSync(join(projectRoot, "apps/desktop/src-tauri/icons/icon.ico"))).toBe(false);
  });

  it("rejects non-square source", async () => {
    const root = makeTempDir();
    const source = writeSource(root, 1024, 512);
    const { runner } = makeRunner();
    await expect(runGenerateIcons({ sourcePath: source, projectRoot: root, runner }))
      .rejects.toThrow(/square|1024x512/i);
  });

  it("rejects source smaller than 512px", async () => {
    const root = makeTempDir();
    const source = writeSource(root, 256, 256);
    const { runner } = makeRunner();
    await expect(runGenerateIcons({ sourcePath: source, projectRoot: root, runner }))
      .rejects.toThrow(/512/i);
  });

  it("passes -o temp directory and copies expected desktop/mobile/store files", async () => {
    const root = makeTempDir();
    const source = writeSource(root);
    const { runner, calls } = makeRunner();
    const result = await runGenerateIcons({ sourcePath: source, projectRoot: root, runner, platform: "linux" });

    expect(calls).toHaveLength(1);
    expect(calls[0].command).toBe("node");
    expect(calls[0].args[0]).toMatch(/tauri\.js$/);
    expect(calls[0].args.slice(1, 4)).toEqual(["icon", source, "-o"]);

    const icons = join(root, "apps/desktop/src-tauri/icons");
    for (const name of ["32x32.png", "128x128.png", "128x128@2x.png", "icon.png", "icon.ico", "StoreLogo.png", "Square44x44Logo.png"]) {
      expect(existsSync(join(icons, name))).toBe(true);
    }
    expect(existsSync(join(icons, "64x64.png"))).toBe(false);
    expect(existsSync(join(icons, "icon.icns"))).toBe(false);
    expect(existsSync(join(root, "apps/desktop/src-tauri/gen/android/app/src/main/res/android/ic_launcher.png"))).toBe(false);
    expect(existsSync(join(root, "apps/desktop/src-tauri/gen/android/app/src/main/res/ic_launcher.png"))).toBe(true);
    expect(existsSync(join(root, "apps/desktop/src-tauri/gen/ios/App/App/Assets.xcassets/AppIcon.png"))).toBe(true);
    expect(result.copied.length).toBeGreaterThan(0);
  });

  it("uses cmd /c on win32", async () => {
    const root = makeTempDir();
    const source = writeSource(root);
    const { runner, calls } = makeRunner();
    await runGenerateIcons({ sourcePath: source, projectRoot: root, runner, platform: "win32" });
    expect(calls[0].command).toBe("cmd");
    expect(calls[0].args[0]).toBe("/c");
    expect(calls[0].args[1]).toBe("node");
    expect(calls[0].args[2]).toBe(join(DEFAULT_PROJECT_ROOT, "apps/desktop/node_modules/@tauri-apps/cli/tauri.js"));
  });
});
