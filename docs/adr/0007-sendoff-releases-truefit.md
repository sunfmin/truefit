# 7. sendoff releases truefit

Status: accepted, 2026-12-28. Supersedes `0003-releases-are-signed-and-notarized-by-the-taps-workflow.md`.

## Context

The old release script kept the tag and workflow run in shell variables.
If GitHub accepted a dispatch but its reply was lost, the script could
remove a tag while the tap was still building it.

## Decision

Only when the owner asks for a release, run `sendoff plan truefit`.
Review the commits, version, order and any refusals, then run
`sendoff run <plan id>`. Resume an interrupted release with the same id.

sendoff checks the planned commit, pushes the tag, dispatches the tap's
workflow and waits for it. It verifies the formula, signed archive and
local installation. A published version keeps its tag.

For macOS, the signing identity and the notary key live only in
sunfmin/homebrew-tap, and only its `release` workflow signs. The tap
notarizes the universal binary and publishes it alongside the Linux and
Windows archives built by [fit.yml](https://github.com/sunfmin/homebrew-tap/blob/main/.github/workflows/fit.yml)
from the same tag.

## Consequences

sendoff and the tap both call `packaging/release.sh build vX.Y.Z OUT`.
It stamps the version from the tag via `TRUEFIT_RELEASE` and leaves
`Cargo.toml` alone. The gate runs `sendoff check` for the release build
and formula, and `packaging/release.sh dry` for the development version.
