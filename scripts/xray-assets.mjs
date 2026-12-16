// Xray release asset mapping. Mirrors the server's backend/scripts/xray-assets.mjs.
export const XRAY_VERSION = "v26.11.9";

// Geo assets bundled next to the core. geoip.dat ships inside each Xray
// release zip; geosite.dat comes from runetfreedom/russia-blocked-geosite
// (full file incl. ru-blocked categories) — see RUNETFREEDOM_RELEASE.
export const GEO_ASSETS = ["geoip.dat", "geosite.dat"];

// Pinned runetfreedom geosite release (rebuilt upstream every ~6h; bump
// deliberately per app release). Env GEOSITE_VERSION overrides at fetch time.
export const RUNETFREEDOM_RELEASE = "202612151511";

// Xray v26.11.9 publishes exactly two Android assets. No armv7/x86 Android
// zips exist — do not invent them. Names are the Tauri sidecar triples used
// by the Android JNIlib/sidecar resolver.
export const ANDROID_XRAY_ASSETS = [
  { asset: "Xray-android-arm64-v8a.zip", triple: "aarch64-linux-android" },
  { asset: "Xray-android-amd64.zip", triple: "x86_64-linux-android" },
];

const CANDIDATES = {
  win32: {
    x64: ["Xray-win7-64.zip", "Xray-windows-64.zip"],
    arm64: ["Xray-win7-arm64-v8a.zip", "Xray-windows-arm64-v8a.zip"],
    ia32: ["Xray-win7-32.zip", "Xray-windows-32.zip"],
  },
  linux: {
    x64: ["Xray-linux-64.zip"],
    arm64: ["Xray-linux-arm64-v8a.zip"],
    arm: ["Xray-linux-arm32-v7a.zip"],
    ia32: ["Xray-linux-32.zip"],
  },
  darwin: {
    x64: ["Xray-macos-64.zip"],
    arm64: ["Xray-macos-arm64-v8a.zip"],
  },
  android: {
    arm64: ["Xray-android-arm64-v8a.zip"],
    x64: ["Xray-android-amd64.zip"],
  },
};

const TARGET_TRIPLES = {
  win32: {
    x64: "x86_64-pc-windows-msvc",
    arm64: "aarch64-pc-windows-msvc",
    ia32: "i686-pc-windows-msvc",
  },
  linux: {
    x64: "x86_64-unknown-linux-gnu",
    arm64: "aarch64-unknown-linux-gnu",
    arm: "armv7-unknown-linux-gnueabihf",
    ia32: "i686-unknown-linux-gnu",
  },
  darwin: {
    x64: "x86_64-apple-darwin",
    arm64: "aarch64-apple-darwin",
  },
  android: {
    arm64: "aarch64-linux-android",
    x64: "x86_64-linux-android",
  },
};

export function assetNamesFor(platform, arch) {
  const names = CANDIDATES[platform]?.[arch];
  if (!names) throw new Error(`Unsupported platform/arch: ${platform}/${arch}`);
  return [...names];
}

export function targetTriple(platform, arch) {
  const triple = TARGET_TRIPLES[platform]?.[arch];
  if (!triple) throw new Error(`Unsupported platform/arch: ${platform}/${arch}`);
  return triple;
}

export function pinnedRelease(platform, arch, tag = XRAY_VERSION) {
  const base = `https://github.com/XTLS/Xray-core/releases/download/${tag}`;
  return {
    tag_name: tag,
    assets: assetNamesFor(platform, arch).map((name) => ({
      name,
      browser_download_url: `${base}/${name}`,
    })),
  };
}

export function selectAsset(release, platform, arch) {
  const names = assetNamesFor(platform, arch);
  for (const name of names) {
    const asset = release?.assets?.find((a) => a.name === name);
    if (asset) return asset;
  }
  throw new Error(`No xray asset found for ${platform}/${arch}`);
}
