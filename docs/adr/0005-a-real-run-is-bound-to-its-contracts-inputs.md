# 5. A real run is bound to its contract's inputs

Status: accepted, 2026-12-12. Source: the owner's question in the control session, 「你再看一下，是什么原因是truefit哪里做得不好，才让默认没有全部实现起来」, and their answer to the recommendations, which included making real-run records stale by content: 「都按照你的推荐开票吧」. ADR 0004 is the first of those recommendations.

## Context

A real run's record was a date and a version. It stayed fresh for `fresh_days` (30), whatever changed in its contract or its stand-in.

## Decision

1. Each record binds its contract's **inputs** by digest (`src/evidence.rs`): its `[[standin]]` as truefit reads it, the stand-in's file, the files its command lines name, its cases' `dir`s and its new `inputs`. A change to any of them makes the record stale at once. Age and the installed version still make it stale too.
   - A) one digest per contract; B) the repo's commit. A: an unrelated commit leaves the record fresh, and an uncommitted change to a stand-in still shows. Codex decided this for the owner when the issue was filed.
2. A record with no digest, written by an older truefit, is still read. It stays stale until the contract is run again.
3. A run that fails, is not run, or runs only some cases leaves the last pass's record as it was. It also keeps a difference it did not rerun. A run whose inputs change while it runs writes nothing.
4. Records keep which parts differ, never what either side printed.
5. `check` reports stale records as `real_runs` and fails on none, because the gate runs no real program. `next` gives each one as a `stale-contract` task. An `inputs` glob that names no file fails `check` as `missing-input`.
   - A) report, fail no gate; B) fail until the record is run again. A: under B, every edit to a stand-in waits on the one machine with the real program. An independent reviewer agreed, on one condition: a stale record gets its own field.

## Consequences

`check` on a copy of testdata/plutil, release builds, 6 runs each: 0.05 to 0.06 s before, 0.06 to 0.07 s after. To rerun it: `cp -R testdata/plutil "$d" && cd "$d" && for i in 1 2 3 4 5 6; do /usr/bin/time -p <truefit> check >/dev/null; done`. The tests `a_real_run_is_stale_once_any_input_of_its_contract_changes_and_only_then`, `a_rerun_records_the_same_and_a_differing_one_keeps_no_output`, `a_missing_input_a_case_not_run_and_an_input_changed_mid_run_record_nothing` and `a_record_without_a_digest_is_stale_until_run_again` hold it.
