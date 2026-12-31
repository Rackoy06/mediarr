# Contributing

[AGENTS.md](AGENTS.md) holds the binding rules for people and AI agents. This page covers the practical workflow. Mediarr has no public contribution process yet, and its licence is undecided.

## Workflow

1. Read [STATUS.md](docs/STATUS.md), then the documents relevant to your change.
2. Define a focused scope and acceptance criteria. Claude coordinates related implementation tasks within the approved phase.
3. Implement that scope with tests, including failure cases, and update the affected documents.
4. Report the files changed, commands run, exit codes, test counts, skipped checks and known gaps.
5. GPT independently reviews meaningful checkpoints and high-impact changes. Review the relevant diff and test evidence, and rerun targeted checks where the risk or evidence warrants it. Authors cannot accept their own work as independently reviewed.

Record significant decisions as [decision records](docs/decisions/README.md). Commits, pushes, releases, deployments and destructive actions need the owner's authorisation.

## Building and checking

```powershell
pwsh -File scripts/check.ps1 -Scratch <directory outside OneDrive>   # all native and web gates
pwsh -File scripts/check.tests.ps1                                   # tests for the check script
python scripts/smoke.py <path to release binary>
```

Add `-UpdateLocks` to `check.ps1` after changing dependencies. Each run makes a new `run-*` directory and deletes nothing, so remove old ones yourself. Do not run `npm` or `cargo build` inside the OneDrive folder.

Run `cargo deny check` and `npm audit` (in `frontend/`) when dependencies change. See [dependencies](docs/DEPENDENCIES.md).

## Test data

Use synthetic fixtures, temporary directories and local mock services. Never use real media, credentials, private library listings or live provider accounts.
