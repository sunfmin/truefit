# 4. `truefit check` is the gate's one step, and finds stand-ins by default

Status: accepted, 2026-12-12, from the owner's question in the control session, 「是什么原因是truefit哪里做得不好，才让默认没有全部实现起来」, and their answer to the recommendations: 「都按照你的推荐开票吧」.

## Context

On one repo `truefit contract` passed (2 stand-ins checked, exit 0) while `truefit next --all` gave 9 stand-ins without a contract and 3 unmarked candidates, also exit 0, in 88 s. A gate ran `contract`; nothing failed it. With no `[contract] standins`, no stand-in was looked for, so a repo hid them by declaring nothing.

## Decision

1. `truefit check` is the gate's step: the stand-ins' cases, the stand-ins found without a contract, faults, promises and candidates, each judged by the code `contract` and `promise` run, the suite listed once. It runs no real program, TLC or simulation: those stay `next`'s.
2. `next` keeps its tasks and exit 0: `[idle]` reads them.
3. Stand-ins are looked for in default places too, tests/standins/ (where the generators of agent-cli, tide-cli and agent-xcode put them) and the places repos already use. A missing `truefit.toml` reads as an empty one.
4. A program there is a stand-in; another file there is a data fixture.

## Consequences

Measured with the debug build (`/usr/bin/time -p ./target/debug/truefit <cmd>`):

- truefit itself: `contract` 0.00 s, `check` 2.19 s; nearly all of it is `cargo test --workspace -- --list`, which `truefit promise` costs too (1.9 to 2.3 s), and which the old gate never ran.
- The sample of 11 stand-ins with 2 declared (the test `check_blocks_eleven_stand_ins_with_two_registered_and_next_still_gives_the_tasks`): `contract` 0.02 s, exit 0; `check` 0.02 s, exit 1, 12 failing; `next --all` still gives the 9 `no-contract` tasks.

A gate moving onto `check` goes red on what `next` held as tasks; the manual's upgrade section says how to clear it.
