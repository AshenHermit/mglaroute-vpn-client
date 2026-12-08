# Linux AppImage build environment for mglaroute-vpn-client.
#
# AppImages must be built on the *oldest* distro they are meant to run on: the
# bundled compiler/linker decides the minimum glibc version and linuxdeploy
# copies the host's GTK/WebKit stack into the bundle. Building on a newer host
# (e.g. Debian 12) produces a bundle whose libpango needs a newer libharfbuzz
# than Ubuntu 22.04 provides:
#
#   symbol lookup error: libpango-1.0.so.0: undefined symbol:
#     hb_ot_layout_get_horizontal_baseline_tag_for_script
#
# Ubuntu 22.04 is the oldest base that ships libwebkit2gtk-4.1-dev, which
# Tauri v2 requires. Do not "upgrade" this image without re-checking that.
FROM ubuntu:22.04

ENV DEBIAN_FRONTEND=noninteractive \
    CARGO_HOME=/opt/cargo \
    RUSTUP_HOME=/opt/rustup
ENV PATH=/opt/cargo/bin:$PATH

# Tauri v2 Linux prerequisites + the tooling the bundler shells out to.
# `file` is required by linuxdeploy-plugin-appimage; `xvfb` lets the build
# smoke-test the GUI headlessly.
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      build-essential \
      ca-certificates \
      curl \
      file \
      git \
      libayatana-appindicator3-dev \
      libgtk-3-dev \
      librsvg2-dev \
      libssl-dev \
      libwebkit2gtk-4.1-dev \
      pkg-config \
      xvfb \
 && rm -rf /var/lib/apt/lists/*

# Node 22 + the pnpm major declared by the repo's packageManager field. Do not
# hardcode a major here: corepack-style mismatch with package.json breaks the
# AppImage build inside this image the same way pnpm/action-setup fails in CI.
RUN curl -fsSL https://deb.nodesource.com/setup_22.x | bash - \
 && apt-get install -y --no-install-recommends nodejs \
 && npm install -g corepack \
 && corepack enable

# Rust stable. cargo/rustup caches live outside the workspace so a bind-mounted
# repo never inherits host-owned root files in target/.
RUN curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable \
 && rustc --version \
 && cargo --version

WORKDIR /work

# Mounted at run time by scripts/appimage-build.sh:
#   /work       the repository (read-write; target/ is shared with the host)
#   /binaries   pre-fetched apps/desktop/src-tauri/binaries (xray + geo assets)
#   /out        apps/desktop/src-tauri/target: the finished AppImage is copied
#               here so the host finds it in the usual bundle path.
VOLUME ["/binaries", "/out"]

COPY scripts/appimage-build-inner.sh /usr/local/bin/appimage-build-inner.sh
RUN chmod +x /usr/local/bin/appimage-build-inner.sh

ENTRYPOINT ["/usr/local/bin/appimage-build-inner.sh"]
