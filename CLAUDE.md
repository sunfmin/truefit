# truefit

A CLI that keeps a system's tests and models true to the real system: stand-ins answer as their real programs do (contracts), a simulation's failing seed reruns exactly, a model is checked against real runs (traces). Its users are AI agents; `truefit --help` is their manual (`src/manual.md`). Keep it true whenever behaviour changes.

What truefit is and is not: `docs/adr/0001-truefit-holds-the-ties-between-tests-models-and-the-real-system.md`.

## Checks

- The director coordinates one directory on one branch from a Rex pane. Use `ringmaster start` for a second agent, including the one who picks mutants for a change that adds source lines. Keep the mutants record with the change (`slimfit --help`).
- Workers test their edits and commit them. Use `ringmaster ask` for a decision and `ringmaster done` to report the changes, commits, tests and work left.
- Review the crew's work with `ringmaster log` or follow `ringmaster changes --since <cursor>`. The director runs `./gate.sh` once and pushes `main`. Track leftover work in GitHub issues.
- Only when the owner asks for a release, run `sendoff plan truefit`. Review the plan, then run `sendoff run <plan id>` (ADR 0007).
