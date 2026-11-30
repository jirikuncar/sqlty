---
name: release
description: Prepare the next sqlty release - pick the version, bump every place with scripts/bump_version.py, draft hand-written release notes from merged PRs, open the bump PR on request.
metadata:
  internal: "true"
---

# Prepare a release

1. Last tag: `gh release list -L 1`. List PRs merged since: `gh pr list --state merged --search "merged:>DATE"`.
2. Version: breaking user-visible change or removed option is at least minor before 1.0. Ask with a questionnaire when unclear.
3. Bump: `uv run python scripts/bump_version.py X.Y.Z`, then `--check`. Add any versioned file it missed to `PLACES`.
4. Notes (the GitHub Release body is hand-written): highlights, breaking changes with migration, features, fixes, perf with numbers, contributors. Leave out tests, CI and dependency-only PRs. Save the draft as a file for review.
5. Comparison pages (`docs/alternatives.md`, `docs/vs-*.md`): for each, install the latest release of the other tool, re-run the inputs its Sources name, and update the tested versions, the table rows and the "What SQLTy is missing" list (drop what the release added, and check each issue link is still open: `gh api repos/jirikuncar/sqlty/issues/N -q .state`). Then set `verified: "X.Y.Z"` in its front matter; `test_comparison_page_is_verified_for_this_release` fails until every page has it. A page whose claims can't be re-checked is reported to the maintainer, not bumped.
6. Branch `release/X.Y.Z`, push. Open the PR only when asked.
7. After merge, when the maintainer says to release (with the notes pasted into a draft `vX.Y.Z` first if they want them published with it; otherwise they edit them afterwards): `gh workflow run pypi.yml --ref main -f version=X.Y.Z` (one run publishes the GitHub Release with the sqlty-vet archives, keeping the notes of a hand-written draft, PyPI, npm, Homebrew, the Go tag and starts VS Code); check `pypi.yml` and the binary, sqlty-vet, npm, Go tag (`go/vX.Y.Z`), Go action and VS Code jobs, and which channels actually published.

Never tag, publish or upload any other way, and start the release run only on the maintainer's word.
