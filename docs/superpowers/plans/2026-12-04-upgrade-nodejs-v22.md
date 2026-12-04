# Implementation Plan: Upgrade Node.js to v22.14.0 (Latest LTS)

This plan outlines the steps to upgrade the Node.js version baseline from v20 to v22 across the `mglaroute-vpn-client` workspace.

## Affected Files
- `package.json`
- `docker/appimage/Dockerfile`
- `.github/workflows/ci.yml`
- `.github/workflows/release.yml`
- `docs/superpowers/plans/2026-11-26-ui-redesign-shell.md`

## Tasks
1.  **Update `package.json`:** Change `engines.node` to `">=22"`.
2.  **Update `docker/appimage/Dockerfile`:** Change `setup_20.x` to `setup_22.x`.
3.  **Update GitHub Actions:** Search for `node-version: 20` and `setup-node@v4` configurations in `.github/workflows/` and update to v22.
4.  **Update Documentation:** Update references to Node 20 in `docs/superpowers/plans/2026-11-26-ui-redesign-shell.md`.
5.  **Verify:** Run `pnpm test` to ensure stability with the new runtime.
6.  **Commit:** Stage and commit changes.
