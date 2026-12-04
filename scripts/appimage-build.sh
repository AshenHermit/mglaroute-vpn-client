#!/usr/bin/env bash
# Build the Linux AppImage inside an ubuntu:22.04 container.
#
# AppImages must be built on the oldest distro they target. Building on a
# newer host (Debian 12, Ubuntu 24.04) produces a bundle whose bundled
# libpango needs a newer libharfbuzz than Ubuntu 22.04 ships:
#
#   libpango-1.0.so.0: undefined symbol:
#     hb_ot_layout_get_horizontal_baseline_tag_for_script
#
# On this machine the client itself runs in a Debian bookworm container, so
# there is no Docker daemon to drive: this script also works as the documented
# recipe to run on any host that has docker (or podman, via DOCKER=podman).
#
# Usage: scripts/appimage-build.sh [--no-cache]
set -euo pipefail

cd "$(dirname "$0")/.."
repo=$(pwd)
image="mglaroute-appimage:ubuntu-22.04"
docker_bin=${DOCKER:-docker}

no_cache=()
if [ "${1:-}" = "--no-cache" ]; then
  no_cache=(--no-cache)
fi

if ! command -v "$docker_bin" >/dev/null 2>&1; then
  echo "appimage-build: '$docker_bin' not found. AppImage must be built on Ubuntu 22.04;" >&2
  echo "install docker (or podman and pass DOCKER=podman) and re-run." >&2
  exit 1
fi

binaries="$repo/apps/desktop/src-tauri/binaries"
out="$repo/apps/desktop/src-tauri/target"

# The container has no network for crates, so fetch the pinned xray + geo
# assets on the host first (anti-DPI is Windows-only and not needed here).
echo "appimage-build: fetching pinned binaries on the host"
pnpm binaries:fetch:linux

echo "appimage-build: building $image"
"$docker_bin" build "${no_cache[@]}" -t "$image" docker/appimage

echo "appimage-build: running the build"
"$docker_bin" run --rm \
  -v "$repo:/work" \
  -v "$binaries:/binaries:ro" \
  -v "$out:/out" \
  "$image"

appimage=$(ls "$out/release/bundle/appimage/"*.AppImage 2>/dev/null | head -1 || true)
if [ -z "${appimage:-}" ]; then
  echo "appimage-build: no AppImage in $out/release/bundle/appimage" >&2
  exit 1
fi
echo "appimage-build: $(basename "$appimage")"
