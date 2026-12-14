---
title: Branches and checks
summary: Changes land on develop. Maintainers promote a checked commit to main to start a release.
---

## Work on develop

Rebase onto `origin/develop` before pushing directly to `develop` so the history stays linear. Run [the local checks](/contributing/develop#check-your-changes) first. Dependabot also targets `develop` with its update pull requests.

## What CI runs

The **Checks** workflow runs on every push to `develop` and on pull requests targeting `develop` or `main`.

- Windows and macOS build and test the parts of the app that changed. Windows uses a Dev Drive for Rust builds.
- Formatting, Vue type checks and frontend tests run on macOS to avoid repeating platform-independent work.
- Other jobs test the release scripts, lint workflow files and [check the documentation](/contributing/docs#docs-check). The Docs job is advisory.

A running check on `develop` finishes even if another push arrives. Only the newest waiting push runs next. CI compares it with the last successful commit so it checks changes from any skipped pushes too.

CodeQL scans `develop` on push and scans Rust weekly. **Prune caches** keeps the latest Cargo cache for each job and operating system.

## Promote a release

Maintainers should confirm that local `develop` points to the checked commit and both required platform jobs passed. Fast-forward `main` to that commit:

```bash
git push origin develop:main
```

The protected `main` branch requires those checks and can’t be deleted. A push to `main` starts [Release](/contributing/release) without running the same checks again.
