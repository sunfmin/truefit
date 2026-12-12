# 6. A contract names the machine that verifies it; the user says how to reach it

Status: accepted, 2026-12-12. It has the same source as ADR 0005: one of the recommendations the owner accepted was "a named machine to verify on" (「都按照你的推荐开票吧」).

## Context

In dockhand (github.com/sunfmin/dockhand), the committed records of its Rex and Tailscale contracts came from another Mac, which had Tailscale 1.106.5. The machine meant to verify them ran all 8 cases, all agreeing, against 1.104.4. Nothing in either record could tell the two runs apart.

## Decision

1. `target = "<label>"` in a `[[standin]]` names the machine that verifies the contract. The repo holds only the label. The user's targets file (`src/target.rs`) holds how to reach it, outside every repo: its `host`, a `via` command (ssh is one), truefit's path there, and the `repos` it may run. No login, host list or credential enters a repo.
2. `contract --real --on <target>` copies the contract's inputs into a fresh directory there and runs `--there` in it. The answer must come from the target's host, from the same truefit, and over inputs with the same digest. Otherwise the run is `not run` and records nothing. It never falls back to running here. A pass records the label and the version found there.
3. Nothing connects to a target unasked. Only `--on` runs a contract there, and only when the target lists the repo by its origin. A contract that names a target runs here only when this host is that target. `check` runs no real program. `next` neither runs nor reads the version of a contract whose target is elsewhere. It asks for the run `--on` its target.
4. A record from elsewhere is stale for a contract that names a target. `check` and `next` share that judgment with ADR 0005's.

## Consequences

A live check on one Mac, in a scratch repo, with release builds: a stand-in of `tailscale version` against Tailscale 1.104.5, run `--on` a target whose `via` is `sh -c`. It agreed in 0.89 s and recorded the target.

The same target with another `host` was not run ("answered from host …"). A contract naming another target was not run. `check` took 0.10 s and named the record stale once it came from another label, or once its stand-in was edited. The tests `a_real_run_on_a_target_is_verified_and_recorded_and_never_falls_back_here` and `a_contract_with_a_target_is_run_and_judged_only_as_its_targets` hold the rest.

On mini-jp (truefit 0.1.46 on both ends, `via` ssh in BatchMode, a scratch copy of dockhand's Rex and Tailscale stand-ins with `target = "mini-jp"`, read-only cases only), from the control center Mac: Rex agreed in 1.275 s (version 1.0.1), Tailscale in 1.338 s (1.104.4), each recorded `target = "mini-jp"`, and `check` named both `real_runs.fresh`. A run `--on` another target (0.009 s) and one through an unreachable `via` (0.070 s) were not run and wrote nothing. Rerun it there with `truefit contract --real <rex|tailscale> --on mini-jp`.
