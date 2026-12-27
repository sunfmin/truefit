# truefit

Keeps a system's tests and models true to the real system.

truefit is made for AI coding agents. A system's tests run against stand-ins
of the programs it drives, a simulation runs it under seeded faults, and a
model checks its design; each is only as good as its tie to the real thing.
truefit holds those ties and tells the agent what to do where one is missing
or stale.

The manual is `truefit --help`, and it is the only copy.

## Install

Use Homebrew on macOS (Apple silicon or Intel) or Linux (ARM64 or x86_64).

```sh
brew install sunfmin/tap/truefit
```

On Windows x64 or Windows 11 on ARM with x64 emulation, run these commands in PowerShell. Add the bucket once.

```powershell
scoop bucket add sunfmin https://github.com/sunfmin/scoop-bucket
scoop install sunfmin/truefit
```

Use Git Bash with `sh` on PATH for shell commands in project checks.

The macOS binary is universal (Apple silicon and Intel), Developer ID
signed and notarized (ADR 0003).

## Develop

- `truefit next --plan` prints a ringmaster plan for the director. See
  `truefit next --help` for the command to start a crew.
- The director runs `./gate.sh` once before landing the pull request. It checks
  formatting, clippy, the tests through `slimfit check`, `truefit check`,
  `docfit check` and the release script without publishing.
- At the owner's request, release with `packaging/release.sh cut vX.Y.Z`.
  It builds the release, pushes the tag and runs
  sunfmin/homebrew-tap's release workflow, which signs, notarizes and publishes
  the formula `sunfmin/tap/truefit` (ADR 0003).

The decisions are in `docs/adr/`.
