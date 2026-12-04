// Build the Tauri v2 updater manifest (`latest.json`) from signed bundle
// artifacts. Run inside the release workflow after downloading the build
// artifacts; all bundles and their `.sig` files are expected in `<dir>`
// (defaults to the current directory).
//
//   node scripts/generate-latest-json.mjs <version> <tag> <owner/repo> [dir]
//
// Produces `latest.json` in `<dir>` and prints it to stdout.
import { readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const [version, tag, repo, dir = '.'] = process.argv.slice(2);

if (!version || !tag || !repo) {
  console.error('usage: generate-latest-json.mjs <version> <tag> <owner/repo> [dir]');
  process.exit(2);
}

const base = `https://github.com/${repo}/releases/download/${tag}`;
const files = readdirSync(dir);
const signatureOf = (asset) => readFileSync(join(dir, `${asset}.sig`), 'utf8').trim();

const platforms = {};

// Windows NSIS installer: mglaroute_<ver>_x64-setup.exe (+ .sig).
const nsis = files.find((f) => /_x64-setup\.exe$/.test(f));
if (nsis) {
  platforms['windows-x86_64'] = { signature: signatureOf(nsis), url: `${base}/${nsis}` };
}

// Linux AppImage: prefer the updater .AppImage.tar.gz, fall back to the raw
// .AppImage when no updater archive was produced.
const linux =
  files.find((f) => /_amd64\.AppImage\.tar\.gz$/.test(f)) ||
  files.find((f) => /_amd64\.AppImage$/.test(f));
if (linux) {
  platforms['linux-x86_64'] = { signature: signatureOf(linux), url: `${base}/${linux}` };
}

if (Object.keys(platforms).length === 0) {
  console.error('generate-latest-json: no signed bundles found.');
  process.exit(1);
}

const manifest = {
  version,
  notes: `mglaroute ${tag}`,
  pub_date: new Date().toISOString(),
  platforms,
};

writeFileSync(join(dir, 'latest.json'), JSON.stringify(manifest, null, 2));
console.log(JSON.stringify(manifest, null, 2));
