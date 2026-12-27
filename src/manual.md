# `truefit`

Keeps a system's tests and models true to the real system.

You (the agent) test a system through stand-ins of the programs it drives,
simulate it under seeded faults, and model its design. Each is only as good as
its tie to the real thing: a stand-in that answers as the real program does
not makes every test pass while the real system breaks. truefit holds those
ties, and tells you what to do where one is missing or stale.

`truefit --help` is this whole manual; `truefit <command> --help` is that
command's section of it alone.

truefit is installed as a Homebrew formula (`brew install sunfmin/tap/truefit`;
factorium cuts each version and upgrades it). `truefit --version` names the
release, `truefit X.Y.Z`, as its tag `vX.Y.Z`; a build that is not a release
says where it was built, `truefit X.Y.Z+<commits>.g<commit>[.dirty]`: the
nearest version tag (or, without one, Cargo.toml's version), the commits since
it, and the commit.

## Output

Commands other than help, version and `next --plan` print one JSON object
on stdout with a `next` field. Exit 0: everything passed. Exit 1: something
failed or was not run; each part says which, and `next` says what to do. Exit
2: the command could not finish; it prints `{"error": [{"fault": "...", "fix":
"..."}, ...]}`, every fault it found with what fixes it. Do every fix, then run
it again.

## Its files

Everything truefit keeps is under `.truefit/`, committed. Two of its records
are rewritten whole by a command any host reruns from the repo, so on a
merge conflict take either side and rerun the command for
`.truefit/models/*.json` (`truefit model`) and `.truefit/sim.reached.json`
(`truefit sim`). The rest are
written once, or by hand, and are merged as they are: the marks, one file
each in `.truefit/marks/<hash>.json`, so two branches marking different
hashes never touch one file; kept seeds, counterexamples, traces, and a
contract's records of real runs.

## What it reads of git

truefit compares with no base branch: it reads no merge base, no
`origin/HEAD` and no remote, and never fetches. It reads the history of
`HEAD`, in these commands:

- `truefit contract` and `truefit sim`: none. A shallow clone is enough.
- `truefit check`: the blame `truefit promise` reads.
- `truefit model`: only `HEAD`'s hash, for its record. A shallow clone is
  enough.
- `truefit promise`: `git blame` of truefit.toml, to date the grace of a
  `kept` or a `why` with no end; `--mark`, also the log `next` reads.
- `truefit next`: that blame, the log (`fixed-often`), and the diff from
  each model's `commit` to the working tree (`stale-model`).

Run `promise` and `next` in a full clone (in GitHub Actions,
`actions/checkout` with `fetch-depth: 0`). A shallow one is not detected,
and its answers can be wrong: blame dates old lines at the oldest commit
fetched, so a grace that ended looks open and `promise` can pass; fixes not
fetched are not counted; and a model whose `commit` was not fetched is
reported stale.

## `truefit check`

The gate's step: every tie truefit can judge without the real system, in
one run. Put it in the gate in place of `truefit contract` and `truefit
promise`; it runs their code, each once.

- It looks for the repo's stand-ins (below) and runs every case of each
  declared one against the stand-in alone, as `truefit contract` does.
- It judges every promise and candidate as `truefit promise` does,
  running `[promises] tests` once when a promise names a test and
  `gh issue view` for GitHub issues that bound a `kept` or `why`.
- It runs no real program, no TLC and no simulation, never fetches, and
  writes nothing: what a real run, a model or a seed owes is `truefit
  next`'s.

It exits 0 when nothing fails, 1 when something does, 2 on a fault in
`truefit.toml` or a `[promises] tests` that fails or passes `tests_limit`;
a failing listing's fault holds its exit code and the last 20 lines of
its stderr, where a broken build says why.
A repo without `truefit.toml` is checked as one declaring nothing, so
removing the file, or a declaration, hides nothing from it. Its answer:

- `failing`: each thing that fails, with its `kind`, `summary`, the
  `files` to change and its `fix`:
  - `no-contract`: a stand-in found that no `[[standin]]`'s `run` names
    (as the stand-in, or as its wrapper).
  - `empty-path`: a `[contract] standins` path that holds no file.
  - `outside-paths`: a declared stand-in whose file no stand-in path
    covers, so one added beside it would go unseen.
  - `failing-case`: a declared stand-in that cannot run one of its cases.
  - `standin-without-faults`: a declared stand-in with no `faults` and no
    `no_faults` for it as it is now.
  - `missing-input`: a declared stand-in whose `inputs` glob names no
    file here.
  - `unchecked-promise`, `unreached-promise`, `unbacked-promise`,
    `unnamed-promise`: a promise `truefit promise` reports so (a test it
    names the suite does not list, a renamed one among them).
  - `missing-source`: a promise whose `source` is no file here.
  - `moved-promise`: a promise whose `says` no longer stands at its
    `source` (`truefit promise`'s `moved`); its `fix` names the
    `file:line` where it stands now, or says to re-home the promise or
    remove it.
  - `unmarked-candidate`, `unregistered-promise`: a candidate not marked,
    or marked a promise that no `[[promise]]` registers.
- `standins`: the paths `looked` under, and how many stand-ins were
  `found`, `registered` (found and named by a `[[standin]]`), those
  `unregistered`, how many `declared`, and those `unchecked` (failing a
  case, or without faults).
- `real_runs`: each declared stand-in's last passing real run, `fresh` (its
  names) or `stale` (each `name`, `why` and the `accept` command that runs
  it again), judged as `truefit next` does but for the installed version,
  which only running the real program's `version` command tells (`truefit
  contract`, what a real run is bound to). A stale one fails no gate:
  `next` gives it as a task, done where its real program runs.
- `promises`: the `sources` read, how many promises are `registered`,
  `checked` and `failing`, how many `candidates`, and how many of them
  `unmarked` and `unregistered`.
- `next`: what to do. A repo with no stand-in found or declared and no
  promise or candidate passes, and `next` says it checked nothing; one
  with stand-ins found and none registered says so first.

### Where stand-ins are looked for

Under each path of `[contract] standins` (a glob, or a directory standing
for its files) and, in every repo, under the default places:
`tests/standins/`, `tests/fake/`, `tests/fakes/`, `tests/fake-*`, the
same under `Tests/` (as Swift names it) and under `crates/*/`. A path is
matched as the disk matches it: on a case-insensitive disk (a Mac's)
`tests/standins/x` and `Tests/standins/x` are one stand-in, found as the
disk spells it, and a `run` may name it either way. A new stand-in goes
in `tests/standins/`, where the generators (agent-cli, tide-cli,
agent-xcode) put theirs; declare `standins` only for another place. A
stand-in is a program found there:
a file that is executable, opens with a `#!` line, or is a script's
source by its extension (`.sh`, `.bash`, `.zsh`, `.py`, `.rb`, `.pl`,
`.js`, `.mjs`, `.ts`, `.swift`, `.rs`, `.go`). Any other file there (a
JSON state, a plist, a recorded answer) is a data fixture, never asked
for. Not looked for: a stand-in elsewhere (a cargo example, a script
under `scripts/`), unless a path names its place; one built at test time
and never committed; and a fake inside the system's own code (a trait's
test double), which no contract can hold.

### From `contract` and `next` in a gate

`truefit next` reports tasks and exits 0 even when work remains. To move a gate
onto `check`, replace its `truefit contract` (and any `truefit promise`)
with `truefit check`, run it, and do each `failing` by its `fix`, most
often by `truefit next --all`'s task of the same stand-in or promise; a
`[contract] standins` path that holds nothing is dropped or corrected,
and a stand-in kept outside the stand-in paths gets its directory
declared. A gate that must not wait on the release runs the truefit it
builds, as truefit's own does (`./target/debug/truefit check`).

## `truefit contract`

Each declared stand-in and its real program answer the same cases alike.

- `truefit contract`: runs every case against the stand-ins alone. Cheap:
  the gate runs it through `truefit check`. A stand-in that cannot run one of its declared cases fails.
  Each stand-in's `real_run` is its last passing real run, or null: never.
  `checked` counts the stand-ins it ran. With no `[[standin]]` declared it
  still exits 0 (the gate's step then holds the first one declared), answers
  `checked: 0`, and its `next` says it checked nothing.
- `truefit contract --real [<name>]`: runs every case (of one stand-in, or of
  all) against the stand-in and its real program, and compares their answers.
  Never in a gate: the real program may be slow, costly or absent. A case
  whose answers differ fails, and prints both (`standin`, `real`) and which
  parts `differ`. When every case agrees, its record is written to
  `.truefit/<name>.json`: the `date`, the real program's `version`, the
  truefit that ran it (`by`), each case's result (`cases`), and the
  contract's inputs it ran (`inputs`, each file's SHA-256, and their
  `digest`; below). When a case differs, the same with which parts of
  each case `differ` is written to `.truefit/<name>.differ.json`, until a
  real run of every case finds none differing and removes it. Neither
  keeps what either side printed: the answers are only in the report.
  Commit `.truefit/`, so the contract's freshness and its differences are
  in git and not on one host.
- A real run that fails, or is not run, or runs only some cases, never
  refreshes the record of the last pass; one whose inputs change while it
  runs (the digest before and after differ) fails and writes nothing.
- A real program truefit cannot run here (not found, or its `ready` command
  fails: no login, no account, no device) is `not run`, with what it `needs`.
  It is never a pass: run it where it can run.
- A case whose own `ready` fails here (a fault the real program cannot be made
  to produce on this host: an unreachable network) is `not run`, with its
  `needs`; the other cases still run, but the real run is `not run` and
  records nothing.
- A `ready` or `version` command still running after `fact_limit` seconds is
  killed with every process it started, and named as timed out: its `ready`
  is not met (`not run`), its version unknown (`next` says so in `notes`).

Run from the directory holding `truefit.toml`; command paths with a `/` in
them are relative to it, others are looked up on PATH.

### On a named machine: targets

A contract whose real program answers differently from machine to machine
(a device, a login, a version) names the one that verifies it:
`target = "<label>"` in its `[[standin]]`. The repo holds the label only.
How to reach it is the user's, in their targets file (`TRUEFIT_TARGETS`,
else `truefit/targets.toml` under `XDG_CONFIG_HOME`, else `~/.config`),
never in a repo:

```toml
[target.mini]
host = "mini"                          # what `hostname -s` answers there; checked on every run
via = ["ssh", "mini"]                  # runs one shell line there, given as its last word (none: this host is it)
truefit = "/opt/homebrew/bin/truefit"  # truefit there (default `truefit` on its PATH)
repos = ["github.com/owner/repo"]      # the repos whose commands may run there, by their origin
```

- `truefit contract --real [<name>] --on <target>`: runs the real run on
  that target. A target missing from the file, or one whose `repos` does
  not list this repo's origin, is a fault (exit 2) and nothing runs. With a
  `via`, the contract's inputs (as they are here, committed or not) and
  `truefit.toml` are copied to a fresh directory there, removed after, and
  `truefit contract --real <name> --there` runs in it. Its answer must come
  from the target's `host`, from the same truefit as here, and over inputs
  of the same digest; else, and when `via` fails, answers no run, or passes
  `real_limit`, the run is `not run` with why, records nothing, and is never
  run here in its place. Without `via`, this host must be the target's
  `host`. A pass records the target's label as `target`, and the version
  found there.
- `truefit contract --real <name> --there`: what `--on` runs on the
  target: the real run there, writing nothing, its report with `there`
  (this host's name, its truefit, the inputs' digest, the version).
- A contract that names a target runs only by `--on` that target: `--real`
  alone runs it here only when the targets file says this host is it, and
  else is `not run` naming the `--on` command; `--on` another target is
  `not run`. No command connects to a target unasked: `check` never runs a
  real program, and `next` neither runs nor reads the version of a contract
  whose target is not this host, and asks for the run on it.

### `truefit.toml`

```toml
[contract]
standins = ["tools/fakes"]             # where else the repo's stand-ins live (beside the defaults, `truefit check`)
fresh_days = 30                       # a passing real run older is stale (default 30)
fact_limit = 10                       # seconds a `ready` or `version` command may take (default 10)
real_limit = 300                      # seconds `next`'s real run, or one on a target, may take (default 300)

[[standin]]
name = "git"                          # what `--real <name>` names
run = ["tests/fake-git"]              # the stand-in's command line
real = ["git"]                        # the real program's
needs = "git 2.x on PATH"             # what a real run needs (default: `real` on PATH)
target = "mini"                       # the machine that verifies it (above; default: any)
ready = ["git", "config", "user.name"] # must succeed, or the real run is not run
version = ["git", "--version"]        # its first line is kept as the version
compare = ["exit", "stdout", "stderr", "files"] # default: exit and stdout
normalise = [{ pattern = '\d{4}-\d\d-\d\d', replace = "<date>" }]
faults = ["push-rejected", "unreachable"] # the failures it answers, each held by a case
fault_env = "FAKE_GIT_FAULT"          # tells the stand-in which (default TRUEFIT_FAULT)
# no_faults = { why = "...", sha256 = "..." } # instead: no call of it can fail usefully
inputs = ["tests/lib/*.sh"]           # further files its runs read (each glob must name one)

[[standin.case]]
name = "status-clean"                 # each case: a command line, stdin, environment
dir = "testdata/clean-repo"           # copied into a fresh directory it runs in
args = ["status", "--porcelain"]      # appended to `run` and to `real`
stdin = ""
env = { GIT_PAGER = "cat" }
files = ["out.txt"]                   # files it writes there, compared under `files`

[[standin.case]]
name = "push-unreachable"
fault = "unreachable"                 # the stand-in runs with FAKE_GIT_FAULT=unreachable
args = ["push", "origin", "main"]     # the real side, never told, fails for real
ready = ["sh", "-c", "! curl -sm2 https://example.com"] # else this case is not run,
needs = "a host with no network"      #   with what it needs
```

`run` may start with a wrapper (a script that runs the program it is given
and prints only what the system reads of its answer): `run = ["tests/shape",
"tests/fake-git"]`, `real = ["tests/shape", "git"]`. The stand-in is then the
word of `run` naming a file under the stand-in paths (`[contract] standins`
and the default places, `truefit check`), by its path or, when
one file there has that name, by its name alone (`"fake-git"`, for a wrapper
that runs it from beside itself); else `run[0]`. A wrapper may sit among the
stand-ins itself: a word past it is the stand-in before it is. That file is what the
contract covers and what `no_faults` hashes. The real
program is `real`'s word in the same place when `real` starts with the same
wrapper (else `real[0]`).

A wrapper runs in the case's fresh directory, and is given:

- the stand-in's word, and the real program's, as an absolute path when it
  has a `/`: run it as given, never joined to the repo's root. In the answers
  that path is put back as `truefit.toml` writes it.
- every other word as it is written: a bare name, its own options, the case's
  `args`. With no stand-in path holding the stand-in, its word too.

What a wrapper prints does not tell whether the stand-in ran, so truefit reads
the stand-in's file before each case. One that is gone is `cannot run`, and
fails; so is one with a `#!` line that is not executable (`chmod +x` it, even
when its wrapper copies it or hands it to an interpreter) or whose interpreter
(or the program `env` finds on the case's PATH) is missing. A file without a
`#!` line may be a module its wrapper loads, so only its being there is
checked. An exit code fails no case here: a stand-in may rightly exit 2. So a
wrapper that fails before it runs the stand-in still passes here: run it once
by hand, and `--real` shows the case as differing.

Both sides run each case in their own fresh directory. That directory's path
becomes `<dir>` in their answers; then each `normalise` rule (a regex and its
replacement) is applied to stdout, stderr and the files, on both sides alike.
Normalise only what differs from run to run (dates, temporary paths, ids,
versions), never what the system decides on.

A stand-in's `faults` are the failures it can answer. Each is a name its
`fault_env` variable selects (how the stand-in reads it is the repo's own);
the stand-in side of a case with `fault` runs with it set, the real side
without, so the case passes only when the stand-in's failure answers as the
real program's does. Each declared fault needs at least one such case.

### What a real run is bound to

A real run's record holds only for the inputs it ran, its `inputs`:

- its `[[standin]]` as truefit reads it (`run`, `real`, `ready`, `version`,
  `compare`, `normalise`, `faults`, `fault_env`, `inputs` and every case's
  `args`, `stdin`, `env`, `dir`, `files`, `fault` and `ready`), under the
  key `truefit.toml [[standin]]`; not `name`, `needs` or `no_faults`, which
  only describe it, and not comments, order or any other `[[standin]]`;
- the stand-in's file, and each file under the repo a word of its command
  lines names by a relative path (a wrapper, a script `ready` runs);
- every file under each case's `dir`;
- each file `inputs` names: what its runs read that no command line names
  (a module the stand-in or its wrapper loads). A glob that names no file
  here is a `missing-input` in `truefit check`, and no real run runs.

A record is stale, until its contract's real run passes again, when:

- any of those inputs changed since (its digest differs): at once, without
  waiting for `fresh_days`. The reason names each input that changed. A
  change elsewhere in the repo, another contract's among it, leaves it be;
- it binds no inputs: an older truefit wrote it, a `date` and a `version`
  only. It is still read and shown, and is stale until run again;
- it is older than `fresh_days`, or (`truefit next`, which runs the
  `version` command) another version is installed here now.

`truefit check` reports this as `real_runs` and fails on none of it; `truefit
next` gives each stale one as a `stale-contract` task. One judgment
(`src/evidence.rs`) answers both.

### What a contract covers

Every answer of the real program that the system under test reads: each
command line it runs, each output it parses, each exit code it branches on,
each file it reads back, its errors as well as its successes. Read the
system's code where it calls the program, not the stand-in: a case for each
call site and each answer it tells apart. Compare the parts it reads, and no
more. A behaviour the system relies on that no case holds is untested
against reality; when one breaks in production, add the case first. A
difference from the real program that you find and no case shows (read in
its code, its docs or a run) is written as a case, never only in a comment:
the real run records it as differing (`differing-case`) until the stand-in
or the system changes.

Faults are found the same way: at each call site, read the error path. A
stand-in that can only succeed makes a test of every failure impossible to
write, and none is worse than a failure after a step that took effect
elsewhere (a token issued, a file written, a message sent). sesame#24:
its refresh drops a token the provider just issued when the store's write
fails, so a rotating provider's login is lost; its stand-in of `op`
answered no failed write, its contract held only the answers sesame tells
apart (and it treats every failed write alike), and line coverage counted
the save covered on success. For each call whose error the system handles,
or drops, after an earlier step took effect: declare the fault, a case
whose real side fails so, and the system's test that runs it. A stand-in
none of whose calls can fail usefully gets `no_faults`, with why and the
stand-in's SHA-256: it is not asked again until the stand-in changes.

`testdata/plutil/` is a worked example: a stand-in of macOS `plutil` that
agrees (with one fault, a write plutil refuses), a wrong one that differs
and declares no fault, and one no contract declares.

## `truefit sim`

Seeded runs of the system's own simulation; a failing seed is kept and
reruns exactly.

- `truefit sim [--seeds N | --budget <seconds>]`: reruns every kept seed
  first, as regressions, then runs new seeds: `[sim] seeds` of them, `N`, or
  as many as fit in the budget (at least one). `new.seeds` names every new
  seed it ran, each with its `result`, so a later step (a trace check of
  each) can run them again by `truefit sim --seed <s>`. Each new seed that
  fails is run a second time and kept in `.truefit/seeds/<seed>.json` with
  its verdict and every line it printed; `new.failing` holds its full
  report, printed with its `rerun` command. Commit
  `.truefit/seeds/`: kept seeds are the repo's, not one host's.
- `truefit sim --seed <s>`: reruns one seed. A kept one is compared with its
  kept lines. When they differ it runs once more: two reruns that differ are
  `nondeterministic`, a failure, with `differs`, the first line they differ
  at (`line`, `then`, `now`); two that agree mean the system's code changed
  since, and they replace the kept lines (`changed` says where). A seed not
  kept runs as a new one.
- A kept seed that passes again stays kept, rerun on every `truefit sim`.
  `truefit sim --forget <s> --why "<reason>"` removes one that passed when
  last run; commit that with the reason. A seed that still fails is never
  forgotten: fix what it reaches.
- A run whose last line is no verdict is `broken`: not kept, and it stops
  the new seeds, as it would break on every one.

It exits 0 when every seed passed, 1 when one fails, is nondeterministic or
broken. Each report has the seed's `result` (`passes`, `fails`,
`nondeterministic`, `broken`), its `verdict`, its `steps` and `rerun`. A
plain `truefit sim` (kept seeds and new) also prints `reached`, each
invariant its steps named in `checked`, with how many seeds did and the
first, and writes it, with the date and the seeds run, to
`.truefit/sim.reached.json` (commit it): what `truefit promise` reads.

### `[sim]` in `truefit.toml`

```toml
[sim]
run = ["tests/sim"] # the simulation's command line; truefit appends the seed
seeds = 20          # new seeds per `truefit sim` (default 20)
code = ["src/queue/*.rs"] # the system's files it runs, beside `run`'s own
```

truefit runs it from the directory holding `truefit.toml`. New seeds are
decimal numbers below 2^32; one given to `--seed` may be any letters,
digits, `-` and `_`.

### What a simulation is

truefit does not write it: the system's repo does, in its own language,
running its own code. From the seed alone it:

- runs the system's own code step by step against stand-ins (with
  contracts, so they answer as the real programs do), the order of events
  and the faults (a crash, a lost message, a timeout) chosen from the seed;
- has one clock, which only the simulation moves, and one random source,
  seeded by the seed: no wall time, process ids, threads' order or a hash
  map's order, or its runs of one seed differ;
- has a round it can step: each step one event, delivered to the system's
  code as the real world would deliver it;
- checks the invariants after every step, each with one home the system's
  own checks (and its model) use too, not a copy for the simulation;
- prints one JSON line per step, `{"step": 3, "event": "...", "state": {...},
  "checked": ["applied-once"]}` with the state the invariants read and the
  invariants, by name, it checked in a state they are about (not where one
  holds vacuously: applied-once after a message's first delivery), and a
  final verdict line:
  `{"verdict": "pass"}`, or `{"verdict": "fail", "invariant": "<name>",
  "step": 3}`. A panic of the system's code is caught and printed as a
  failed invariant, so the run still ends with its verdict.

`testdata/sim/` is a worked example: a queue whose worker can crash between
applying a message and acking it, with a bug some seeds reach (a crashed
message is applied twice), and `sim-nondeterministic`, the same made
nondeterministic on purpose (a restarted worker named by its process id).

## `truefit model`

The system's models (TLA+), checked by TLC, and its runs checked as traces
of them.

- `truefit model [<name>]`: checks every declared model (or one) with TLC,
  each within its `limit`. Each report has its `result` (`passes`, `fails`,
  `timed out`, `stalled`, `broken`), `states` (distinct) and `depth`, the
  `seconds` that passed and the `cpu_seconds` TLC used. A
  model that fails has TLC's `error` (`Invariant AppliedOnce is violated.`)
  and the `behaviour` that reaches it: each state with the `action` that
  took it there and its variables. One that is `broken` (TLC ended with no
  verdict: it could not parse or evaluate the model, ran out of its `heap`,
  or its JVM was killed by another process) has its `exit` (`exit status:
  1`, `signal: 9 (SIGKILL)`). One `timed out` used up its `limit`, and one
  `stalled` met the backstop (below): truefit killed both. Each of these
  three has the `output` TLC printed from its first error. Cheap when the bounds are small: put it in the gate. With it, at
  once, it reruns the model's committed traces (`traces`): each under
  `.truefit/traces/<name>/accept/` must be `allowed`, and each under
  `reject/` `disallowed`, its records breaking one of the config's
  invariants or properties (`breaks`, at `breaks_at`; the unmapped
  variables keep their initial values). A property (`PROPERTY`) reads the
  trace as the whole run: its records, then nothing more, the last state
  forever; so `P ~> Q` breaks when the run ends owing, a record with `P`
  and no `Q` in it or after it (`breaks_at`: the last record); an action
  property `[][A => B]_vars` breaks at the record whose step breaks it. Any that is
  not fails the model, `wrong` naming each trace: an accept trace
  disallowed is a guard too strict; a reject trace allowed is a model too
  permissive; one that breaks nothing, a property too weak. Fix the model or the code; never weaken the property,
  or drop the trace, to pass. A trace whose check `stalled` answered nothing:
  the report's `stalled` names it, and a model that else passes is `stalled`.
  Each run is recorded in
  `.truefit/models/<name>.json` (`commit`, `result`, each trace's, and a
  hash of the `inputs`: the spec, config and traces); commit it.
- `truefit model [<name>] --trace <file>`: checks a run's records as a
  behaviour of the model that declares a `[model.trace]` mapping (name it
  when more than one does). The records are the file's JSON lines that have
  a `step` (the simulation's step lines, or a real run's in the same shape;
  other lines are skipped), or the `lines` of a kept seed
  (`.truefit/seeds/<seed>.json`); a line with a `verdict` is none. From
  the model's initial state, each
  record must be one step of its next-state action, with every mapped
  variable equal to the record's; unmapped variables may take any value the
  model allows (TLC tries each). `allowed`: the model has a behaviour that is
  this run. `disallowed`: the first `record` no step of the model reaches
  (`step`, the record's own), with the last allowed record, `after` (null:
  the first record is disallowed). `broken`: TLC could not evaluate the
  mapping on a record (`output`: a field the record lacks, say), or ended
  with no verdict (`exit`, as a model's). The trace
  check asks only whether the model allows the run; the model's properties
  are `truefit model`'s.
- `truefit model <name> --config <cfg> [--keep] [--limit <seconds>]`:
  checks the model under another TLC config (deeper bounds, other
  constants; relative to truefit.toml), within `--limit` of CPU time (its own `limit`
  when none). The report is the model's, with the `config`. With `--keep`,
  a behaviour TLC finds breaking an invariant is a **kept counterexample**:
  written to `.truefit/counterexamples/<name>/<hash>.json` (`kept`), with
  the config's text, the `invariant`, the `behaviour`, the `limit`, the
  date `found` and the truefit (`by`) that found it, its `hash` that of the
  config's text and the invariant. Commit it. Every `truefit model` reruns
  each kept counterexample beside the committed config, within its kept
  limit, and reports each in its model's `counterexamples` (`hash`,
  `invariant`, `result`: `fails`, with TLC's `error`, or `passes`, `timed
  out`, `stalled`, `broken`; `mark` and `why` when marked `not`), recording its
  `last` result in its file. A kept one that fails does not fail the exit:
  the committed config's verdict stays the gate's, and `truefit next` asks
  for it (`counterexample`) until it passes or is marked `not`.

It exits 0 when every model passes (or the trace is allowed, or the other
config passes), 1 when not; a kept counterexample's result is not counted.

A `limit` counts the CPU time of the `java` process, not the time that
passes, so a busy host fails no sound model. It counts all the JVM's
threads (its start, compiler and GC too), so on an idle host `cpu_seconds`
can be more than `seconds`. The backstop is by the clock: a run still going
after 10 times its `limit` is killed as `stalled`. It hung, or the host gave
it next to no CPU: run it again, and leave the model's bounds as they are.
Both bound each TLC run: a model's own, a trace's, a kept counterexample's.

TLC is the one release truefit pins, its `tla2tools.jar` checked against
the pinned SHA-256 (each report's `tlc` names both, and the jar). truefit
downloads it once from the official release into
`~/.local/share/truefit/tlc/<version>/`; set `TRUEFIT_TLC_FROM` to a URL (or
`file://` path) of a copy of that release where GitHub is out of reach: one
whose checksum differs is refused. TLC runs on `java` (11 or later) on PATH.
It runs in a temporary directory of its own (TLC's java temp dir too, so
runs at once on one host do not share unpacked modules); nothing but the
record is written in the repo. A model's checks, TLC's and each committed
trace's (each its own JVM), run at most four at once (fewer on a host with
fewer CPUs). Each JVM is sized to the one worker TLC checks with: one CPU
for its GC and compiler threads, and the model's `heap`. A check that panics is a fault naming its trace.

### `[[model]]` in `truefit.toml`

```toml
[[model]]
name = "queue"             # what `truefit model <name>` names
spec = "models/Queue.tla"  # relative to truefit.toml; modules it EXTENDS beside it
config = "models/Queue.cfg" # TLC's config: CONSTANTS, SPECIFICATION, INVARIANT ...
limit = 60                 # seconds of CPU time TLC may use on it (default 300)
heap = 1024                # MB of Java heap TLC may take on it (default 1024)
init = "Init"              # the initial predicate and next-state action
next = "Next"              #   a trace is checked against (these are the defaults)
# The coverage record: the code each action (or property) stands for, and
# the commit at which you last confirmed the model describes it.
commit = "42a65a58620cc50dc65af3c1ed5884a887984259"
# `function` lists the functions (`Type::method, other`); a change makes the
# model stale only where it falls in their lines (from the line that names
# one after `fn`, `def`, `function` ..., or as a macro's first argument, to
# where its braces close). Without
# `function`, or where it is prose or not found, the entry covers the whole file.
covers = [
  { action = "ApplyAck", file = "src/worker.rs", function = "Worker::ack" },
]

# The model's variables, each a TLA+ expression over one record `r`
# (JSON objects are records, arrays sequences; other numbers and null are
# strings, and keys that are no TLA+ name are left out).
[model.trace]
applied = "r.state.applied"
head = "r.state.next"
```

A trace's check keeps the config's CONSTANT sections and replaces the rest.

### What to model

truefit does not write the model; the system's repo does. Each model's
scope is one promise and the factors behind it (the steps, faults and
orders that can break it), not the whole system: a second promise is a
second model, unless the same factors are behind both. Model the design
where a bug costs the most and tests reach the least: what runs at once or
in an order the system does not choose (workers, retries, crashes and
restarts, messages lost or delivered twice, a lease that expires), where
every order of events must keep a promise (exactly once, no lost update,
one leader, a queue that drains). Not what one function computes: a test
or a verifier on the code does that better.

How to tell a promise that needs a model (and a simulation): it holds
across steps the system does not order itself. Ask of it: can two of the
system's processes, workers or sessions act on the same thing at once? Can
it crash or restart between two of the steps, and start again? Does it
retry, hold a lease or a lock that expires, or wait on a queue? Can a
message, an event or a command it sends be lost, delayed, reordered or
arrive twice? One yes is enough. A promise only one function's answer
keeps (a parse, a format, a computed limit) is a test's. The registry
(`truefit promise`) holds each promise to this: one of the concurrent kind
needs both `sim` and `model`.

- One action for each step the code takes as one indivisible step, named
  as the code names it; a step the code can be interrupted in the middle
  of is two actions. Each action is in `covers`, with the file and
  function it stands for.
- Variables for the state those steps read and write, no more; constants
  for the sizes (messages, workers), as small as still finds the bugs
  (two or three of each, mostly). A model TLC cannot finish within its
  `limit` needs smaller bounds, not a larger limit.
- The faults the real world brings (a crash between two steps, a message
  lost, a timeout) as actions of their own.
- A counterexample found beyond the committed config (a deeper `Depth`,
  more workers, a config of your own) is kept: `truefit model <name>
  --config <cfg> --keep`, and commit it. Never only written in a comment:
  a comment outlives no task, and the gate, at the committed bounds, never
  sees it.

### How to write its properties

- An invariant states, of every state, the promise in one sentence of the
  system's words (`AppliedOnce == \A m \in 1..N : applied[m] <= 1`: no
  message is applied twice), and has one home: the simulation's and the
  code's own checks state the same, by the same name.
- A type invariant (`TypeOK`) catches a modelling error early; it is not
  the promise.
- A property you have not seen fail proves nothing: break the model as the
  code could break (drop a check, swap two steps) and see TLC find it, then
  put it back.
- When TLC finds a behaviour that breaks a property, read it in the
  system's words: a bug in the design (fix the code and the model alike)
  or a modelling error (fix the model). Never weaken the property to pass.
- Map the records the simulation (and the real system) prints to the
  model's variables in `[model.trace]`, and check its runs with
  `--trace`: a run the model does not allow means the model and the code
  disagree, at that step.

### A model checks a promise only when it is backed

TLC passing is not enough: a model can pass and never reach a state the
system reaches (guards too strict, state abstracted away), or allow what
the system must not (transitions too permissive). A trace alone is not
enough either: a model bent to a trace can lose the property. So a model
named by a promise's `model <name>` checks it only when its last
`truefit model`, of the inputs as they are now, shows all three:

1. TLC passes: the config's invariant (or property) of the promise's name
   holds.
2. Accepted: a trace of a real run, or of a passing seed, is `allowed`,
   its file committed under `.truefit/traces/<name>/accept/`.
3. Rejected: a trace that breaks the promise (a failing seed's lines,
   `.truefit/seeds/<seed>.json`, or a run written by hand that does the
   wrong thing) is `disallowed` and breaks the promise's invariant or
   property, committed under `.truefit/traces/<name>/reject/`. A property
   `P ~> Q` is broken by a finite run that ends owing: `P` held at a record
   and `Q` at none from there to its end.

Check each with `truefit model <name> --trace <file>` before you commit it.
Where one is missing the promise is `unbacked` (`truefit promise`) and
`truefit next` gives an `unbacked-model` task.

Where pstack's `create-formal-verification-skill` is installed
(`~/.claude/skills/` or `~/.agents/skills/`), run
`/create-formal-verification-skill` to choose the target and write the
model with it, then declare that model here; its
`maintain-formal-verification-skill` brings one back in line.

`testdata/sim/` is a worked example: `Queue.tla`, the queue's design (the
worker marks a message done when it applies it, so a redelivery is not
applied again), passes; the simulation's runs are its traces. Seed 1 runs
every message once, `allowed`; seed 3 crashes after applying message 2 and
applies it again when it is redelivered, `disallowed` at step 3:

```sh
./sim 1 > ok.jsonl  && truefit model --trace ok.jsonl   # allowed
./sim 3 > bad.jsonl && truefit model --trace bad.jsonl  # disallowed, step 3
```

Both are committed, `.truefit/traces/queue/accept/1.jsonl` and
`reject/3.jsonl`, so `truefit model` reruns them: weaken `AppliedOnce`
(`applied[m] <= 2`) and it fails naming the reject trace; give `ApplyAck`
a guard too strict (`head < N`) and it fails naming the accept trace.

## `truefit promise`

Each promise the system makes, tied to the check that keeps it. A system's
SPEC, README and ADRs make promises ("never", "exactly once", "at most
one", "within N seconds"); one no check keeps can break unseen.

- `truefit promise`: reports each `[[promise]]` by its `status`: `moved`
  (its `says` no longer stands at its `source`: in the paragraph of that
  line, from that line on, compared without whitespace, `*` or backticks;
  `moved_to` is the `file:line` of its source or `[promises] sources`
  where it stands now, when it stands anywhere), `checked`
  (each named check reaches it), `unreached` (a named check never reached
  it: `why` names which), `unbacked` (a model reaches it, but is not
  backed: see "A model checks a promise only when it is backed"),
  `unchecked` (no check, too cheap a one without its reason or past its
  end: see the ladder, a test it
  names the suite does not list, or a `kept` that ended: see "A promise
  is kept only until its end"), `unnamed` (all else holds, but a bare
  `test` names no test: see the ladder), or `kept` (not
  checked, and why, with `until` when it is kept to a date). And `candidates`: the
  sentences of `[promises] sources` with a promise word (never, always, at
  most, exactly once, only, within, every; in Chinese 绝不, 永不, 不会,
  始终, 总是, 仅, 只, 每次, 最多, 至少, 以内, 不超过, 100% …; in
  Japanese 決して, 必ず, 常に, のみ, だけ, 以内, 最大, 一度だけ …; an
  English word matches whole, a Chinese or Japanese one anywhere in the
  sentence), `found` in all, those
  `unmarked`, and those marked a promise that no `[[promise]]` registers
  (`unregistered`); each with its `source` (file:line), `sentence`, `hash`
  and the `rung` its words point to (`test`, or `sim and model` for words
  of what runs at once or out of order: concurrent, retry, crash, lost …,
  同时, 并发, 乱序, 重试, 崩溃, 重启, 丢失, 重复 …, 同時, 並行, 再試行,
  再起動, 重複 …). A sentence ends at `.`, `?` or `!` before a space, at
  `。`, `！` or `？`, and at a hard line break. A
  candidate that holds a registered promise's `says` is that promise.
- `truefit promise --mark <hash> <promise|not> [<hash> <mark>]...
  [--why <reason>]`: marks candidates, each kept in `.truefit/marks/<hash>.json`
  by the sentence's hash (`mark`, `sentence`, `source`, `why`), so one
  marked is not asked again; marks in the old `.truefit/promises.json` are
  read while it exists and moved there by the first `--mark`; a sentence that
  changes has a new hash and is asked again. Commit them. A `fixed-often`,
  `failing-seed-promise`, `counterexample` or `model-owed` task of
  `truefit next` is marked by its evidence's `hash`, only `not`, and with
  its `--why`; a `fixed-often` one is asked again when a new fix changes
  its file.

It exits 0 when every promise is checked, `unnamed` or kept (to an end
not yet passed, or forever) and every candidate is marked and, if a
promise, registered; 1 when not. It runs `[promises] tests` when a promise
names a test, reads GitHub issues with `gh issue view` as described below,
and reads the last `truefit sim` and the models' configs.

### The ladder

A promise's checks, from the cheapest: `test <name>[, <name>...]` (the
system's tests by those names keep it), `contract <stand-in>` (it rests on a real program's answers),
`sim` (the simulation checks it by name), `model <name>` (the model checks
it). Take the cheapest that can break when the promise does. A promise
about what runs at once or in an order the system does not choose (what
to model, above: its words say so, crash, retry, lease, queue, lost,
twice..., or `concurrent = true`) needs both `sim` and `model`; a cheaper
check on one, or `kept`, needs its reason (`why`, the `kept` reason).

A `why` is a decision with an end, as a `kept` is: that no simulation or
model exists yet is the gap, not a reason. Give it `why_until =
"<YYYY-MM-DD>"` or `"owner/repo#N"` (once the date passes or the issue
closes, as for `kept`, it is `unchecked`), or `why_forever = true` with a
`why` that says no order can break it (each step runs alone under one
lock, a single thread). A `why` with neither holds, with a `warning`, for
`[promises] why_grace_days` (30) after its promise's registration (`git
blame` of its `name` line; rewriting the `why` does not move it), then is
`unchecked`; one no git history dates has no grace.

A check is reached, or the promise is `unreached`:

- `sim`: a step of the last `truefit sim` (`.truefit/sim.reached.json`, no
  older than `[contract] fresh_days`) named the promise in its `checked`.
- `model <name>`: that model's config checks an invariant (or property) of
  the promise's name; and it is backed (its last `truefit model` passed
  with an accept trace and a reject trace that breaks that invariant), or
  the promise is `unbacked`.
- `contract <stand-in>`: the stand-in declares a fault (or `no_faults` for
  it as it is now): through one that can only succeed, no test reaches the
  failures a promise is about. Its freshness is `truefit contract`'s.
- `test <name>[, <name>...]`: each name is in the suite's listing, the
  lines `[promises] tests` prints (run in the repo by `sh -c`, killed past
  `tests_limit` seconds; one that fails is a fault, exit 2, holding its exit
  code and the last 20 lines of its stderr); or the promise is
  `unchecked`, its `why` naming the test not listed. A line holds a name when it is the name or ends
  with it after `::`, `/` or `.`, cargo's trailing `: test` aside:
  `cli::kept_once: test` holds `kept_once`, `Suite.Case/test_two` holds
  `test_two`. A name may hold commas, written as listed: from the left,
  the longest run of comma-separated pieces that is a listed test's name
  is one name, so `test a, b` is the test `a, b` where the suite lists it,
  else `a` and `b`. Of a name not listed, the `why` quotes the whole check
  and each piece not found. A listing that fails or runs past its bound is
  a fault (exit 2). A bare `test` names no test: the promise is `unnamed`,
  which does not fail the exit yet, and `truefit next` gives one
  `name-tests` task listing every such promise. Name the test that breaks
  when the promise does; a renamed or deleted test then shows.

Names are compared without case and punctuation: `applied-once` is the
model's `AppliedOnce`.

### A promise is kept only until its end

A promise is `kept` without a check only while the reason it gives holds,
and a reason such as "not built yet" ends. So `kept` names its end, one or
more of:

- `kept_until = "<YYYY-MM-DD>"`: after that date it is `unchecked`.
- `kept_while_absent = ["<path or glob>"]` (`App/**/*.swift`; `**` is any
  directories, none too): once a file it names exists, it is `unchecked`.
- `kept_until_issue = "owner/repo#N"` keeps it until GitHub issue N closes.

For both `kept_until_issue` and `why_until`, truefit runs
`gh issue view N --repo owner/repo --json state`. `OPEN` keeps the reason
in force. `CLOSED` makes the promise `unchecked`. If `gh` is missing,
the lookup takes over 10 seconds or the state is unreadable, the reason
still holds and `truefit promise` reports a `note`.

Old `checkout#N` references belong to a retired tracker. They expire
immediately (`unchecked`) without a lookup. Add the check or replace the
reference with the corresponding GitHub issue after verifying its number.

The first end that passes makes it `unchecked`, its `why` saying which
end passed and the reason it was kept. `truefit next` reports it as the
`unchecked-promise` task "give <name> its check". A promise no check can
ever keep (a legal promise, how the repos are set up) is `kept_forever =
true`, with a `kept` that says why no check can exist.

A `kept` with none of these is kept, with a `warning` and a `suggest`ed
end (`kept_until`, the grace's last day), for 14 days after its line last
changed (`git blame` of truefit.toml); from then on it is `unchecked`, its
`why` saying since when, with a `suggest`ed end from today. A `kept` line
no git history dates (truefit.toml untracked, or no repo) has no grace.
Give each the end its reason names: that is how a repo moves to ends.

### `[[promise]]` in `truefit.toml`

```toml
[promises]
sources = ["SPEC.md", "README.md", "docs/adr/*.md"] # the default
history_days = 180 # how far back `truefit next` reads fixes (the default)
fixed_often = 3   # fixes in history_days that make a file fixed often (the default)
tests = "cargo test --workspace -- --list" # prints the suite's tests, one per line
# (`swift test list`, `go test -list . ./...`, `uv run -q pytest --collect-only -q`)
tests_limit = 120 # the seconds `tests` may take (the default)
why_grace_days = 30 # how long a concurrent promise's `why` with no end holds (the default)

[[promise]]
name = "applied-once"     # the invariant's one name: code, simulation, model
says = "A message is never applied twice." # the sentence, quoted
source = "SPEC.md:12"     # where the system makes it
check = ["sim", "model queue"] # any of test <name>[, <name>...], contract <stand-in>, sim, model <name>
why = ""                  # the reason for a cheaper check on a concurrent one
# with its end: why_until = "2027-03-01" or "owner/repo#12", or why_forever = true
# kept = "<why it is not checked>", in place of check, with its end:
# kept_until = "2027-03-01", kept_while_absent = ["App/**/*.swift"],
# kept_until_issue = "owner/repo#80", or kept_forever = true
# concurrent = true: of the concurrent kind, though its words do not say so
```

`testdata/sim/` is a worked example: `SPEC.md`'s four promises, one checked
and reached (`applied-once`, after `truefit sim` and `truefit model`), one
registered to `sim` and `model queue` that neither reaches (`no-lost-message`), one unchecked,
one kept forever with its reason; and one candidate to mark `not`.

## `truefit next [--all] [--plan]`

What to do about the repo's ties: the next task (`task`), or with `--all`
every one (`tasks`), each with its `kind`, `summary`, `files`, `evidence`,
`steps` and the `accept` command that holds it done; `counts` per kind,
`notes` on what was not looked for, and `by`, the truefit that read them. Do
one task by its steps, run its accept command, commit, then `truefit next`
again. No task is an answer: every tie is fresh. It exits 0 with tasks or
without, 2 on a fault in `truefit.toml`. It runs each stand-in's `version`
command, and a stale contract's real run (below); reads kept seeds without
running the simulation, and compares models' coverage with git, never
running TLC. It checks issue deadlines with `gh issue view` as `truefit
promise` does. It writes nothing in the repo.

`--plan` prints all the tasks from `--all` as a ringmaster plan. A director
in a Rex pane can hand them to a crew from the repo root.

```sh
truefit next --plan | ringmaster plan --crew 'truefit checks' --plan-file -
```

Each task includes its files, evidence, steps and accept command. Tasks
for the same stand-in or model follow one another with `after:` because
they update the same record. Keep `ringmaster wait` running to start
dependent tasks. Track work for later in GitHub issues.

On its own `truefit next --plan` starts no workers. It prints nothing and
exits 0 when there are no tasks. Faults go to stderr with exit 2 and leave
stdout empty.

- `no-contract`: a stand-in under `[contract] standins` (paths, or globs
  whose `*` and `?` match within one path part, `**` any directories; a
  directory stands for its files) or the default places, found and named
  as `truefit check` says, that no `[[standin]]`'s `run` names. Without
  `standins`, only the default places are looked in, and `notes` says so.
- `stale-contract`: a declared stand-in whose last passing real run
  (`.truefit/<name>.json`) is missing, binds no inputs or other inputs than
  the contract has now, ran on another than its `target`, is older than
  `fresh_days`, or is against another version than its `version` command
  answers here now (`truefit contract`, what a real run is bound to), and
  whose real run `next` could not run here. A contract whose `target` is
  not this host `next` never runs, nor reads its version: its task's
  `accept` is the run `--on` its target. For each stale contract `next` runs
  the real run itself, as `truefit contract --real <name>` does but writing
  no record, killed with its children past `[contract] real_limit` seconds:
  when every case agrees there is no task, and `notes` says so with the
  version and the seconds it took (the record stays as committed, so the
  next `next` runs it again); when a case differs it is a `differing-case`
  task with this run's answers; when the real program is missing, its
  `ready` fails, a case is not run or cannot run, or it passes its limit,
  it is this task, its `why` saying which.
- `standin-without-faults`: a declared stand-in with no `faults`, and no
  `no_faults` whose `sha256` is the stand-in's now (`evidence` has it): read
  the system's code at each call to the real program, and declare each fault
  it handles after a step took effect, with its case and the system's test.
- `differing-case`: the last real run found cases whose answers differ
  (`next`'s own, with both sides' `answers`; else `.truefit/<name>.differ.json`,
  which parts differ, the answers left to a run of the accept command):
  make the stand-in answer as the real program does.
- `nondeterministic-sim`: kept seeds whose two runs differed, each with the
  first line they differ at: make the simulation choose all from the seed.
- `failing-seed`: a kept seed that failed when last run: fix the bug it
  reaches.
- `unregistered-promise`: candidates not yet marked, and those marked a
  promise that no `[[promise]]` registers (`evidence`: `unmarked`,
  `unregistered`): mark each, register each promise.
- `unchecked-promise`, `unreached-promise`: a promise `truefit promise`
  reports so, with its report as `evidence`; an unchecked one's summary
  is "give <name> its check: <why>", a `kept` whose end passed among them.
- `name-tests`: one for the repo, every `unnamed` promise in its
  `evidence`: find or write the test that breaks when each promise does,
  and name it in its `test` check.
- `fixed-often`: a file of the system's code changed by `[promises]
  fixed_often` fixes or more (3 by default) in the last `history_days`,
  that no registered promise's check
  covers (a `model`'s `covers` names it; a `sim` check covers `[sim] run`'s
  files and `code`). A fix is a commit whose subject says fix, bug, race,
  duplicate or lost, or that names an issue (`#12`, `factum#30`) whose title
  does, as the subject that lands it gives it (`Land factum#30: <title>`);
  the commits of one issue are one fix. A fit's task is no fix, whatever
  its words: the commit that lands it (`Land <checkout>#N: truefit 0.1.26
  fixed-often: ...`, slimfit's or docfit's alike), nor one naming that
  issue. Not code: files under a directory starting with `.` or named
  `tests`, `test` or `testdata`; Markdown, JSON, lockfiles and text;
  truefit.toml; and a model's own, the files under its `spec`'s and
  `config`'s directory (at the repo's root, its `.tla` and `.cfg` files).
  Gate scripts are code. Only a repo with a `[[model]]` or `[sim]`, the
  checks that can cover a file, is given the task; elsewhere `notes` says
  how many files were fixed often and that no check could cover them.
  `evidence`: each fix's `commits` with their
  subjects. Find the promise the fixes were keeping, register it, and tie
  its check to the file; or mark the task `not` with why. It is asked
  again when a new fix changes the file, not on a commit that is no fix.
  Outside a git repo it is not looked for, and `notes` says so.
- `failing-seed-promise`: a kept failing seed whose failed invariant no
  registered promise names: register the promise it breaks (or name the
  invariant as the registered one), so the seed's fix is tied to it; or
  mark it `not` with why.
- `model-owed`: one for a repo with no `[[model]]` whose concurrent
  promises are held by checks cheaper than `sim` and `model` (but for
  `why_forever` ones): `evidence` lists them. Write the smallest model of
  the order they are about (what to model, above; pstack's
  `/create-formal-verification-skill` where installed) and check them with
  it, or mark the task `not` with why no order can break any of them. It
  is marked by the hash of the promises' names, so a new promise of the
  kind asks again.
- `unbacked-model`: a model a promise names that does not back it: no
  passing `truefit model` recorded of its inputs now, no accept trace it
  allows, or no reject trace that breaks the promise (`evidence`: each
  promise and why).
- `stale-model`: a model whose covered code (`covers`) changed since the
  `commit` its coverage record names (a covered function's lines, or any
  line of a file an entry covers whole), or whose `commit` this repo's
  history lacks: bring the model in line with the code, check it, and move
  `commit` forward. `evidence` names each changed function (`changed`). A
  covered file changed only outside its functions is no task; `notes` names
  it. Outside a git repo it is not looked for, and `notes` says so.
- `counterexample`: a kept counterexample that failed when `truefit model`
  last ran it (`evidence`: its `hash`, `invariant`, `config` and
  `behaviour`): fix the code or the design so the model passes under that
  config too; or, when the owner decides the behaviour is allowed, mark it
  `truefit promise --mark <hash> not --why "<the decision, with its
  issue>"`. Its accept: `truefit model <name>` reporting it `passes`.

`testdata/history/` is a worked example of `fixed-often`: `./history` makes
it a git repo with two fixes of `ledger.awk` (`fixed_often = 2` there), one
its subject calls a fix, one naming an issue whose title says duplicate;
truefit.toml and the model's spec change with both, and truefit's own task
whose title says lost changes `ledger.awk` too: none of these counts.

## How truefit itself is made

For an agent comparing truefit with its siblings (slimfit, docfit), or
changing it; the repo is github.com/sunfmin/truefit.

Its decisions, in `docs/adr/`, the newest last:

- `0001-truefit-holds-the-ties-between-tests-models-and-the-real-system.md`:
  what truefit is and is not.
- `0002-a-promise-registry-ties-each-promise-to-its-check-up-a-fixed-ladder.md`:
  `truefit promise` and its ladder.
- `0003-releases-are-signed-and-notarized-by-the-taps-workflow.md`: the
  release, below; it follows slimfit's ADR 0013 and adds only what is
  truefit's.
- `0004-truefit-check-is-the-gates-one-step-and-finds-stand-ins-by-default.md`:
  `truefit check`, its default stand-in places, and its cost against the
  gate it replaces.
- `0005-a-real-run-is-bound-to-its-contracts-inputs.md`:
  what a real run's record binds, when it is stale, and how `check` and
  `next` report it.
- `0006-a-contract-names-the-machine-that-verifies-it-and-the-user-says-how-to-reach-it.md`:
  targets, `--on` and `--there`, and what never connects to one.

Its release, `packaging/release.sh`, which with no command prints its usage
and exits 2. It signs nothing and takes no secret: the tap
sunfmin/homebrew-tap signs, notarizes and publishes.

- `build vX.Y.Z <outdir>`: builds `aarch64-apple-darwin` and
  `x86_64-apple-darwin` with the version stamped (`TRUEFIT_RELEASE`, read
  by build.rs; Cargo.toml is not edited), checks `truefit --version` says
  it, and `lipo -create`s them: `<outdir>` holds the universal `truefit`
  and the formula `truefit.rb`, its `url` and `sha256` left as `@URL@` and
  `@SHA256@` for the tap. The formula's `desc` is Cargo.toml's
  `description`, its one home; before building, the release refuses one
  that is empty, over 80 characters, starts with the tool's name, says
  `binary` or `parses a command`, or ends with a period. The formula's
  first line is `# audience: agent` exactly when the repo holds
  `skills/truefit/SKILL.md`, truefit's agent skill.
- `cut vX.Y.Z`: what factorium runs (`factorium.toml` `[cut]`, limit 2700 s) in
  a worktree at the base's tip; then factorium tags HEAD and upgrades the
  formula. It builds, pushes the tag, runs `gh workflow run release.yml -R
  sunfmin/homebrew-tap -f repo=truefit -f tag=vX.Y.Z`, and waits for that run,
  at most `RELEASE_WAIT_LIMIT` seconds from its start (2400), polling every
  `RELEASE_POLL` seconds (5 for the run to appear, 15 for it to end). It needs
  only `gh` logged in as a user who may push truefit and dispatch the tap's
  workflow. A failing `gh` poll is tried again; a run with a job GitHub never
  gave a runner, and none that ran and failed, is dispatched again on the same
  tag, within the limit; any other red run fails the cut, its annotations and
  failed log printed. A cut that fails exits 1, or 75 when it gives up at the
  limit only because GitHub gave no runner (a job of its last run had none, and
  none that ran failed or is still running): factorium then cuts again later by
  itself. A cut that ends early cancels the run it last dispatched. The tag it
  pushed is taken away when it ends, as factorium's own tag step fails on a tag
  origin already has; a tag origin already had on HEAD stays, one on another
  commit fails the cut.
- `check-tag vX.Y.Z`: exits 0 if `cut` would take the version, 2 if not.
- `dry`: the build at the development form, `X.Y.Z+<commits>.g<commit>[.dirty]`,
  its formula checked; publishes nothing. `DIST` names another directory
  than `dist/`.

What the gate (`gate.sh`) checks of it, publishing nothing: `check-tag` on
good and bad tags; `packaging/release-test.sh`, the cut above with `gh`,
`cargo`, `lipo` and `rustup` faked, origin a bare repo, and an environment
of `PATH` and `HOME` only, then the formula's `desc` and marker, and `dry`
refusing bad descs; `dry`; and a clone made with `--no-tags`, whose
`truefit --version` must be the development form.
