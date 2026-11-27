# ./github/workflows/README.md
## GitHub Actions maintenance policy

Release workflows use maintained major action tags (`checkout@v4`, `setup-node@v4`,
`upload-artifact@v4`, and similar) instead of unreviewed floating branches. Dependabot
opens weekly pull requests for action updates. Each update must pass the complete release
workflow, including portable extraction, executable startup, workspace `doctor`, and
artifact upload checks, before merge. A future hardening pass may replace these tags with
commit-SHA pins without changing this verification contract.
