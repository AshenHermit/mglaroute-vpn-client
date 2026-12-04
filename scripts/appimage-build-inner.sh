#!/usr/bin/env bash
# Runs inside the ubuntu:22.04 AppImage builder (docker/appimage/Dockerfile).
#
# Contract with the host:
#   /work      bind-mounted repo. target/ is intentionally not shared: cargo
#              stamps fingerprints with absolute paths, so reusing a host
#              target/ from an older distro forces a confusing full rebuild.
#   /binaries  bind-mounted apps/desktop/src-tauri/binaries fetched on the
#              host (network is not trusted inside the build).
#   /out       bind-mounted apps/desktop/src-tauri/target: the finished
#              AppImage is copied here so the host finds it in the usual place.
set -euo pipefail

echo "[appimage] rustc $(rustc --version)"
echo "[appimage] node $(node --version), pnpm $(pnpm --version)"

cd /work

# --frozen-lockfile so a stale lockfile fails loudly instead of silently
# resolving different versions inside the image.
pnpm install --frozen-lockfile

# The bundle step reads xray + geo assets from the real binaries directory.
mkdir -p apps/desktop/src-tauri/binaries
cp -a /binaries/. apps/desktop/src-tauri/binaries/

# No network for the Rust crates here: the host runs this after a local fetch.
pnpm binaries:verify

# Signing is optional for a local artifact; the updater artefacts are only
# meaningful for a published release, and those are built by CI.
pnpm --filter @mglaroute/desktop exec tauri build --bundles appimage

appimage=$(ls apps/desktop/src-tauri/target/release/bundle/appimage/*.AppImage | head -1)
if [ -z "${appimage:-}" ]; then
  echo "[appimage] no AppImage produced" >&2
  exit 1
fi

# Running the AppImage here proves it works on the oldest supported distro:
# if the bundle shipped a pango newer than this image's harfbuzz, the symbol
# lookup failure appears right here instead of on a user's machine.
echo "[appimage] smoke-testing the bundle on ubuntu 22.04"
host_arch=$(uname -m)
lv_arch=$([ "$host_arch" = "x86_64" ] && echo x86_64 || echo "$host_arch")
linuxdeploy=/opt/linuxdeploy/linuxdeploy-"$lv_arch".AppImage
if [ ! -x "$linuxdeploy" ]; then
  curl -fsSL -o "$linuxdeploy" \
    "https://github.com/tauri-apps/binary-releases/releases/download/linuxdeploy-07333c6/linuxdeploy-$lv_arch.AppImage"
  chmod +x "$linuxdeploy"
fi
mkdir -p /tmp/appimage-smoke
cp "$appimage" /tmp/appimage-smoke/app.AppImage
(cd /tmp/appimage-smoke && "$linuxdeploy" --appimage-extract app.AppImage >/dev/null 2>&1) || true
squashfs-root=$(ls -d /tmp/appimage-smoke/squashfs-root 2>/dev/null || true)
if [ -z "$squashfs-root" ]; then
  echo "[appimage] could not extract the bundle for smoke-testing" >&2
  exit 1
fi
xvfb-run -a node scripts/smoke-startup.mjs "$squashfs-root/AppRun"
rm -rf /tmp/appimage-smoke

mkdir -p /out/release/bundle/appimage
cp -a apps/desktop/src-tauri/target/release/bundle/appimage/. /out/release/bundle/appimage/
echo "[appimage] done: $(basename "$appimage") copied to /out/release/bundle/appimage"
