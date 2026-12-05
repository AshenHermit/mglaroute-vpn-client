# Implementation Plan: Add Android APK Build to Release Workflow

**Goal:** Integrate Android Universal APK build and signing into the release workflow.

**Architecture:**
1.  **Workflow:** Add a `build-android` job to `.github/workflows/release.yml`.
2.  **Signing:** Use GitHub Secrets (`ANDROID_KEYSTORE_PROPERTIES`, `ANDROID_KEYSTORE_BASE64`) injected into temporary files.
3.  **Artifacts:** Upload the generated APK as a workflow artifact.
4.  **Publishing:** Update the `publish-release` job in `release.yml` to download the Android artifact and include it in the `gh release create` command.

**Tech Stack:** GitHub Actions, Tauri, Android SDK, Gradle, GitHub CLI

## Global Constraints
- Android signing must use GitHub Secrets (`ANDROID_KEYSTORE_PROPERTIES`, `ANDROID_KEYSTORE_BASE64`) injected into temporary files.
- Build must produce APKs for the two supported ABIs: aarch64 + x86_64.
- Artifacts must be collected and published in the release.

## Tasks

### Task 1: Create `build-android` job in `release.yml`

**Files:**
- Modify: `.github/workflows/release.yml`

- [ ] **Step 1: Define `build-android` job**
  - Add `build-android` job in `.github/workflows/release.yml`.
  - Use `ubuntu-latest`.
  - Set `continue-on-error: true`.
  - Set up Node, pnpm, Java (17), Android SDK, NDK (same as in `ci.yml`).

- [ ] **Step 2: Inject signing secrets**
  - Add a step to decode `ANDROID_KEYSTORE_BASE64` to `mglaroute-release.jks`.
  - Add a step to write `keystore.properties` from `ANDROID_KEYSTORE_PROPERTIES`.

- [ ] **Step 3: Run build command**
  - Stage xray binaries: `pnpm binaries:fetch:android && pnpm binaries:verify:android`.
  - Run `pnpm tauri android build --ci --apk --target aarch64 --target x86_64` in `apps/desktop` (only these two ABIs have staged `libxray.so` in `app/build.gradle.kts`).

- [ ] **Step 4: Upload artifact**
  - Use `actions/upload-artifact@v4` to upload APKs from `apps/desktop/src-tauri/gen/android/app/build/outputs/apk/release/`.
  - Upload build status file.

- [ ] **Step 5: Commit**
  - Commit changes to `release.yml`.

### Task 2: Update `publish-release` job to collect Android artifact

**Files:**
- Modify: `.github/workflows/release.yml`

- [ ] **Step 1: Add `build-android` dependency**
  - Add `build-android` to `needs`.

- [ ] **Step 2: Update assets list**
  - Modify the `assets` bash array to include the downloaded APK.
  - Update guard to allow APK-only releases.

- [ ] **Step 3: Commit**
  - Commit changes to `release.yml`.

### Task 3: Update `scripts/release-config.test.mjs`

**Files:**
- Modify: `scripts/release-config.test.mjs`

- [ ] **Step 1: Update tests**
  - Add tests to ensure `build-android` job exists in `release.yml`.
  - Verify signing configuration in `build-android` job.

- [ ] **Step 2: Verify tests**
  - Run `pnpm vitest run scripts/release-config.test.mjs`.

- [ ] **Step 3: Commit**
  - Commit changes.
