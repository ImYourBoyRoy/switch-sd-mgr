# ./github/workflows/README.md
## GitHub Actions maintenance policy

Release workflows use maintained major action tags (`checkout@v7`, `setup-node@v7`,
`upload-artifact@v7`, `download-artifact@v8`, and similar; see `docs/UPDATE_AUDIT.md`) instead of unreviewed floating branches. Dependabot
opens weekly pull requests for action updates. Each update must pass the complete release
workflow, including portable extraction, executable startup, workspace `doctor`, and
artifact upload checks, before merge. A future hardening pass may replace these tags with
commit-SHA pins without changing this verification contract.

### Release assets

A release publishes stable asset names (no version in the name): the three portable archives
(`Switch-SD-Manager_Windows_Portable.zip`, `Switch-SD-Manager_macOS_Portable.tar.gz`,
`Switch-SD-Manager_Linux_Portable.tar.gz`), one `<archive>.sha256` for each, a combined `SHA256SUMS`, the
SBOM `Switch-SD-Manager.sbom.cdx.json` and a build-provenance attestation for all of them. The app's
self-update (`src-tauri/src/core/selfupdate.rs`, module `assets`) expects exactly these names and refuses a
release without checksums; a unit test fails when a name there is no longer in `release.yml`.
