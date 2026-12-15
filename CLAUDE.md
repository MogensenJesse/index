# Index

## Releases and changelog

- `CHANGELOG.md` is written for the people using the app: one short line per change, in plain language about what
  they see or can now do; no file, function or library names. Each line opens with a **bold keyword** (the feature).
  The same text becomes the GitHub release's notes and shows in the app's update dialog. Sections in this order, empty
  ones left out: `### New`, `### Changed`, `### Fixes`, `### Other`; a handful of lines per release, small tweaks merged.
- Add lines under `## Unreleased` in the same change that ships the feature or fix, not at release time. Once
  released the heading is just `## vX.Y.Z` (no title, no date).
- Never edit version numbers by hand: `package.json` is the single source (`tauri.conf.json` reads it;
  `src-tauri/Cargo.toml` and `Cargo.lock` follow through `scripts/release.mjs`). Semver: patch = fixes only, minor =
  anything new, major = a change that breaks existing settings or files.
- To release, and only when asked: `npm version patch|minor|major` (or an exact number: it checks the changelog,
  bumps the versions, turns `## Unreleased` into `## vX.Y.Z`, commits "Release vX.Y.Z" and tags it), then
  `git push origin main vX.Y.Z` (branch and tag by name). The tag starts `.github/workflows/release.yml`: it builds
  the signed installer and opens a draft release with that changelog section as its notes. Installed copies only see
  the release once the draft is published on GitHub. Never tag or push unasked.
- The release build checks out Image Optimizer next to Index at the commit pinned in `release.yml`, for the
  `vips-pipeline` crate: move the pin when Index needs a newer one. The updater's signing key is the secret
  `TAURI_SIGNING_PRIVATE_KEY` (with `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`); its public half is in `tauri.conf.json`.
  Never replace the key: installed copies only accept updates signed with it.
