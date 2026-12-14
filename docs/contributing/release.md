---
title: Releases
summary: A push to main starts the workflow that versions, builds and publishes Zephyr.
---

## Publish a release

[Promote a checked commit](/contributing/branches#promote-a-release) from `develop`. The **Release** workflow runs only on `main` and relies on the checks that already passed on `develop`.

1. [semantic-release](https://semantic-release.gitbook.io/) reads commits since the last tag. A `feat:` or `fix:` commit normally triggers a release. If no change qualifies, the workflow ends with a warning and publishes nothing.
2. The workflow tags the version and creates a draft release. The notes on [GitHub Releases](https://github.com/z3k-md/zephyr/releases) serve as the changelog.
3. The build stamps the version from the tag without committing changes to `main`. It builds the Windows x64 and Apple silicon installers, signs them for the updater and uploads them to the draft.
4. The publish job writes `latest.json` and publishes the release. Installed copies can now find the update. A final job [rebuilds the site](/contributing/docs#preview-and-publish) with the new download links.

## Retry or rebuild

In GitHub Actions, select **Release → Run workflow** and choose `main`. Leave the tag blank to retry version selection. To rebuild an existing release, enter its tag. The workflow rejects tags whose commits aren’t on `main`.

## Repository secrets

- **Updater:** `TAURI_PRIVATE_KEY` and `TAURI_KEY_PASSWORD` sign the update. The key must match `pubkey` in [`src-tauri/tauri.conf.json`](https://github.com/z3k-md/zephyr/blob/develop/src-tauri/tauri.conf.json) or installed copies will reject it.
- **macOS:** `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD` and `APPLE_SIGNING_IDENTITY` are optional. A consistent signing identity preserves permissions across updates. Without it, the build uses ad hoc signing and macOS may ask again. Neither option notarizes the app.
- **Documentation:** `VERCEL_DOCS_DEPLOY_HOOK` triggers the second production build after publication.

For a local signed build, copy [`.env.example`](https://github.com/z3k-md/zephyr/blob/develop/.env.example) to `.env`, supply the signing credentials locally and run `bun run build`.

## Windows code signing

Windows installers don’t have an Authenticode signature yet. The updater signature doesn’t remove the SmartScreen prompt. Two possible configurations are:

- Import a certificate into the build machine’s store from a `.pfx` secret before `tauri-action`. Configure `bundle.windows.certificateThumbprint`, `digestAlgorithm` and `timestampUrl` in `src-tauri/tauri.conf.json`.
- Use [Azure Trusted Signing](https://learn.microsoft.com/azure/trusted-signing/) with `bundle.windows.signCommand` and `trusted-signing-cli`. Provide Azure credentials to the Windows build job.

Configure the credentials before enabling either option. Missing credentials will fail the build.
