import { spawnSync as nodeSpawnSync } from "node:child_process";
import fs from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
export const DEFAULT_PROJECT_ROOT = path.resolve(HERE, "..");
const DEFAULT_SOURCE = path.join(DEFAULT_PROJECT_ROOT, "assets/app-icon.png");
const CLI = path.join(DEFAULT_PROJECT_ROOT, "apps/desktop/node_modules/@tauri-apps/cli/tauri.js");

const DESKTOP_ICON_NAMES = ["32x32.png", "128x128.png", "128x128@2x.png", "icon.png", "icon.ico"];
const STORE_ICON_NAMES = ["StoreLogo.png", "Square30x30Logo.png", "Square44x44Logo.png", "Square71x71Logo.png", "Square89x89Logo.png", "Square107x107Logo.png", "Square142x142Logo.png", "Square150x150Logo.png", "Square284x284Logo.png", "Square310x310Logo.png"];

function resolveProjectRoot() {
  return DEFAULT_PROJECT_ROOT;
}

function readPngSize(buffer) {
  const sig = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  if (buffer.length < 24 || !buffer.subarray(0, 8).equals(sig)) throw new Error("source is not a PNG");
  return { width: buffer.readUInt32BE(16), height: buffer.readUInt32BE(20) };
}

function spawnRunner({ command, args, cwd }) {
  const result = nodeSpawnSync(command, args, { cwd, encoding: "utf8" });
  return { status: result.status ?? 1, stdout: result.stdout ?? "", stderr: result.stderr ?? "" };
}

function copyFileSafe(src, dest, copied) {
  if (!fs.existsSync(src)) return;
  fs.mkdirSync(path.dirname(dest), { recursive: true });
  fs.copyFileSync(src, dest);
  copied.push(path.relative(process.cwd(), dest) || dest);
}

function copyTree(srcDir, destDir, copied) {
  if (!fs.existsSync(srcDir)) return;
  for (const entry of fs.readdirSync(srcDir, { withFileTypes: true })) {
    const src = path.join(srcDir, entry.name);
    const dest = path.join(destDir, entry.name);
    if (entry.isDirectory()) copyTree(src, dest, copied);
    else if (entry.isFile()) copyFileSafe(src, dest, copied);
  }
}

export async function runGenerateIcons({
  sourcePath = DEFAULT_SOURCE,
  projectRoot = resolveProjectRoot(),
  runner = spawnRunner,
  platform = process.platform,
} = {}) {
  const absoluteSource = path.resolve(sourcePath);
  let buffer;
  try {
    buffer = fs.readFileSync(absoluteSource);
  } catch (error) {
    throw new Error(`Cannot read icon source ${absoluteSource}: ${error?.message ?? error}`);
  }
  const { width, height } = readPngSize(buffer);
  if (width !== height) throw new Error(`Icon source must be square, got ${width}x${height}`);
  if (width < 512 || height < 512) throw new Error(`Icon source must be at least 512x512, got ${width}x${height}`);

  const tempOut = fs.mkdtempSync(path.join(tmpdir(), "mglaroute-icons-"));
  try {
    const args = platform === "win32"
      ? ["/c", "node", CLI, "icon", absoluteSource, "-o", tempOut]
      : [CLI, "icon", absoluteSource, "-o", tempOut];
    const command = platform === "win32" ? "cmd" : "node";
    const result = runner({ command, args, cwd: path.join(projectRoot, "apps/desktop") });
    if (result.status !== 0) {
      throw new Error(`tauri icon failed (${result.status}): ${result.stderr || result.stdout || "unknown error"}`);
    }

    const copied = [];
    const iconsDir = path.join(projectRoot, "apps/desktop/src-tauri/icons");
    for (const name of DESKTOP_ICON_NAMES) copyFileSafe(path.join(tempOut, name), path.join(iconsDir, name), copied);
    for (const name of STORE_ICON_NAMES) copyFileSafe(path.join(tempOut, name), path.join(iconsDir, name), copied);
    copyTree(
      path.join(tempOut, "android"),
      path.join(projectRoot, "apps/desktop/src-tauri/gen/android/app/src/main/res"),
      copied,
    );
    copyTree(
      path.join(tempOut, "ios"),
      path.join(projectRoot, "apps/desktop/src-tauri/gen/ios/App/App/Assets.xcassets"),
      copied,
    );
    return { copied };
  } finally {
    fs.rmSync(tempOut, { recursive: true, force: true });
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    const source = process.argv[2] ?? DEFAULT_SOURCE;
    const { copied } = await runGenerateIcons({ sourcePath: source });
    console.log(`Generated ${copied.length} icon files from ${path.resolve(source)}`);
  } catch (error) {
    console.error(`Icon generation failed: ${error?.message ?? error}`);
    process.exitCode = 1;
  }
}
