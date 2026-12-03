# Glossary

- **Stand-in**: a program a system's tests run in place of a real one it drives (launchctl, tmux, an engine, 1Password's `op`, a store). Also called a fake.
- **Contract**: the cases a stand-in and its real program must answer alike. A stand-in without one is untested against reality.
- **Fault**: a failure a stand-in can answer (a refused edit, an unreachable network), named in its `faults` and held by a contract case whose real side fails the same way. A stand-in with none makes every test through it succeed.
- **Real run**: a contract's cases run against the real program, outside any gate. Its date is the contract's freshness.
- **Simulation**: the system's own code run step by step against stand-ins, its order of events and faults chosen from a **seed**; a failing seed reruns exactly.
- **Kept seed**: a failing seed's record in `.truefit/seeds/<seed>.json` (its steps, its verdict, its last run's verdict, any nondeterminism), rerun first on every `truefit sim`. Its shape is `src/sim.rs`'s alone: other modules ask it (`sim::failing`, `sim::file`, `sim::tasks`), never read the record's fields.
- **Kept counterexample**: a behaviour TLC found breaking a model's invariant under a config beyond the committed one, kept in `.truefit/counterexamples/<model>/<hash>.json` with `truefit model <name> --config <cfg> --keep`, rerun on every `truefit model` (reported, never failing its exit) and asked for by `truefit next` until it passes or is marked `not`. Its shape is `src/counterexample.rs`'s alone.
- **Model**: a specification of the system's design (TLA+), checked by a model checker within bounds.
- **TLC**: the model checker truefit pins (release and checksum) and runs on a model or a trace. What is TLC's own, its install, its JVM, its config, its output and TLA+'s values, is `src/tlc.rs`; what a model means to truefit (backing a promise, coverage, traces) is `src/model.rs`.
- **Trace**: what a real or simulated run recorded, checked as a behaviour of the model.
- **Coverage record**: which code each of a model's actions stands for (file and function), and the commit at which the model was last confirmed to describe it. A change since inside a covered function's lines (or anywhere in a file an entry covers whole) makes the model stale.
- **Invariant**: a property every state must hold; one home, used by the model, the simulation and the code's own checks.
- **Promise**: a sentence the system's SPEC, README or ADRs say of its behaviour ("never", "exactly once", "at most one", "within N seconds"), registered by its invariant's name and tied to the checks that keep it: test, contract, sim, model, cheapest first (the **ladder**). One a named check never reached, or none checks, fails; one about what runs at once or in an order the system does not choose needs a simulation and a model.
- **Candidate**: a sentence with a promise word, not yet marked a promise or not. It is marked by its **hash**: of its words without Markdown marks, so rewrapping or bolding it keeps its mark (`src/prose.rs`, which also reads a document into sentences).
- **Tie**: any of the above that binds a test or a model to the real system.
- **Task**: what `truefit next` answers: a kind, evidence, steps and an accept command, in slimfit's shape. Each tie's module says its own tasks (`contract::tasks`, `sim::tasks`, `model::tasks`, `promise::tasks`, `history::tasks`); `src/next.rs` only gathers and counts them.
- **Glob**: a path pattern in `truefit.toml` (`*`, `?`, `**`, a directory for its files), expanded under the repo by `src/glob.rs`.
