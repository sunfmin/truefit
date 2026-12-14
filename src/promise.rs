//! `truefit promise`: each promise the system makes, tied to the check that
//! keeps it. A promise a named check never reached, or none checks, fails;
//! sentences in the system's docs that read as promises are candidates, marked
//! by the agent until each is registered or marked `not`.

use crate::config::{self, CONFIG, Config};
use crate::contract;
use crate::fault;
use crate::host;
use crate::prose::{has_any, hash, plain, split, stands};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;

/// Where marks are kept, one file per hash, `<hash>.json`: committed. One
/// file each, so two branches marking different hashes never touch one file.
pub const MARKS: &str = ".truefit/marks";

/// Where marks were kept before, all in one object by hash: read while it
/// exists, and moved into [`MARKS`] by the first `--mark`.
const OLD_MARKS: &str = ".truefit/promises.json";

/// The checks a promise may name, from the cheapest.
const LADDER: [&str; 4] = ["test", "contract", "sim", "model"];

/// The words a sentence that makes a promise reads with: English, Chinese,
/// Japanese.
const WORDS: &str = "never, always, at most, exactly once, only, within, every, \
绝不, 决不, 永不, 从不, 不会, 一律, 始终, 总是, 仅, 只, 只有, 每次, 每个, 最多, 至多, 至少, 恰好一次, 以内, 之内, 不超过, 100%, \
決して, 絶対に, 必ず, 常に, 毎回, のみ, だけ, 最大, 少なくとも, 一度だけ, 一回だけ, 超えない";

/// The words of a promise about what runs at once or in an order the system
/// does not choose: one that needs both `sim` and `model`.
const CONCURRENT: &str = "at once, concurrent, concurrently, in parallel, simultaneous, race, out of order, reorder, crash, crashes, restart, retry, retries, lease, queue, lost, twice, deliver, delivered, redelivered, exactly once, at least once, \
同时, 并发, 并行, 乱序, 竞态, 重试, 崩溃, 重启, 中断后, 丢失, 重复, 两次, 恰好一次, 至少一次, \
同時, 並行, 並列, 順不同, 再試行, リトライ, クラッシュ, 再起動, 中断, 失われ, 重複, 二重, 一度だけ";

/// `[promises]`: the files whose sentences are candidates, how many days of
/// history the fixes are read from, how many fixes make a file fixed often,
/// and the command that lists the suite's tests, with the seconds it may take.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Sources {
    sources: Vec<String>,
    pub history_days: u64,
    pub fixed_often: usize,
    tests: Option<String>,
    tests_limit: u64,
    pub why_grace_days: u64,
}

impl Default for Sources {
    fn default() -> Self {
        Sources {
            sources: ["SPEC.md", "README.md", "docs/adr/*.md"]
                .map(String::from)
                .into(),
            history_days: 180,
            fixed_often: 3,
            tests: None,
            tests_limit: 120,
            why_grace_days: 30,
        }
    }
}

/// `[[promise]]`: one promise, the sentence that makes it, and its checks.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Promise {
    /// Its span dates its registration: its line's last change.
    pub name: toml::Spanned<String>,
    says: String,
    source: String,
    #[serde(default)]
    check: Vec<String>,
    pub kept: Option<toml::Spanned<String>>,
    pub kept_until: Option<String>,
    #[serde(default)]
    pub kept_while_absent: Vec<String>,
    pub kept_until_issue: Option<String>,
    #[serde(default)]
    pub kept_forever: bool,
    pub why: Option<String>,
    pub why_until: Option<String>,
    #[serde(default)]
    pub why_forever: bool,
    #[serde(default)]
    concurrent: bool,
}

impl Sources {
    /// The files whose sentences are candidates.
    pub fn sources(&self) -> &[String] {
        &self.sources
    }
}

impl Promise {
    /// The file and line that make it.
    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn checks(&self) -> Vec<(&str, &str)> {
        let mut c: Vec<(&str, &str)> = self
            .check
            .iter()
            .map(|c| c.split_once(' ').unwrap_or((c, "")))
            .collect();
        c.sort_by_key(|(rung, _)| LADDER.iter().position(|l| l == rung));
        c
    }

    fn concurrent(&self) -> bool {
        self.concurrent || has_any(&self.says, CONCURRENT)
    }

    /// Whether it is of the concurrent kind and checked by less than both
    /// `sim` and `model`.
    fn cheaper(&self) -> bool {
        let has = |rung: &str| self.checks().iter().any(|(r, _)| *r == rung);
        self.concurrent() && !(has("sim") && has("model"))
    }
}

/// What is wrong in the `[[promise]]` declarations.
pub fn faults(config: &Config) -> Vec<Value> {
    let mut faults = Vec::new();
    if config.promises.fixed_often == 0 {
        faults.push(fault(
            "[promises] fixed_often is 0, which would make every file fixed often",
            "give the fixes in `history_days` that make a file fixed often, 1 or more (default 3)",
        ));
    }
    for (i, p) in config.promise.iter().enumerate() {
        let n = p.name.get_ref();
        if config.promise[..i].iter().any(|q| q.name.get_ref() == n) {
            faults.push(fault(
                format!("promise `{n}` is declared twice"),
                "give each [[promise]] its own name: its invariant's",
            ));
        }
        if p.kept.is_some() && !p.check.is_empty() {
            faults.push(fault(
                format!("promise `{n}` is both checked and kept"),
                "give it a `check`, or `kept = \"<why it is not checked>\"`, not both",
            ));
        }
        faults.extend(crate::kept::faults(p));
        for (rung, arg) in p.checks() {
            let known = match rung {
                // Its shape alone, before any listing is had: no piece is empty.
                "test" => {
                    let names = crate::suite::names("", arg);
                    arg.is_empty() || names.iter().all(|(n, _)| !n.is_empty())
                }
                "sim" => arg.is_empty(),
                "contract" => config.standin.iter().any(|s| s.name == arg),
                "model" => config.model.iter().any(|m| m.name == arg),
                _ => false,
            };
            if !known {
                faults.push(fault(
                    format!("promise `{n}`: check `{rung} {arg}` names no check here"),
                    "name `test <test>[, <test>...]`, `contract <a declared stand-in>`, `sim` or `model <a declared model>`",
                ));
            }
        }
    }
    faults
}

/// `truefit promise [--mark <hash> <promise|not> ... [--why <reason>]]`.
pub fn run(root: &Path, marks: &[&str], why: Option<&str>) -> Result<(Value, bool), Vec<Value>> {
    let config = config::load(root)?;
    let found = sentences(root, &config);
    if !marks.is_empty() {
        let mut owed = crate::history::found(root, &config).0;
        owed.extend(crate::counterexample::found(root, &config.model));
        owed.extend(model_owed(&config));
        mark(root, &found, &owed, marks, why)?;
    }
    let Judged {
        promises,
        unmarked,
        unregistered,
    } = judge(root, &config, &found)?;
    let failing = |s: &str| promises.iter().filter(|p| p["status"] == s).count();
    let mut next = Vec::new();
    if failing("moved") > 0 {
        next.push("give each `moved` promise its `source` where its `says` stands now (`moved_to`), or, where it stands nowhere, re-home it to the sentence that makes the promise now (its `says` and `source`), or remove the [[promise]] when the system no longer makes it");
    }
    if failing("unreached") > 0 {
        next.push("make each `unreached` promise's named check reach it: a simulation step that checks it by name in a state it is about, a model whose config checks an invariant of its name");
    }
    if failing("unbacked") > 0 {
        next.push("back each `unbacked` promise's model (`why`): commit a run it allows under .truefit/traces/<model>/accept/ and one that breaks the promise under reject/, then `truefit model <model>`");
    }
    if failing("unchecked") > 0 {
        next.push("give each `unchecked` promise its checks from the ladder (`truefit --help`), or the reason it needs none; one whose `kept` ended, or has no end past its grace, needs its check now (`why` says which), or an end that still holds");
    }
    if !unmarked.is_empty() || !unregistered.is_empty() {
        next.push("mark each `unmarked` candidate: `truefit promise --mark <hash> promise|not`; register each marked promise as a [[promise]]");
    }
    let ok = next.is_empty();
    if promises.iter().any(|p| p["warning"].is_string()) {
        next.push("give each promise with a `warning` its end before its grace runs out: a `kept` the end its reason names (`suggest`), a concurrent promise's `why` its `why_until` or `why_forever`");
    }
    if failing("unnamed") > 0 {
        next.push("name the test that keeps each `unnamed` promise in its check, `test <name>`, as `[promises] tests` lists it (`truefit next`: `name-tests`)");
    }
    if next.is_empty() {
        next.push("nothing: every promise is checked and reached, or kept with its reason and its end; commit .truefit/");
    }
    let report = json!({
        "promises": promises,
        "candidates": {"found": found.len(), "unmarked": unmarked, "unregistered": unregistered},
        "next": next.join("; "),
    });
    Ok((report, ok))
}

/// Each promise's report (`status`, and `why` when it fails), and of the
/// candidates `found`, those unmarked and those marked a promise that none
/// registers: what `truefit promise` and `truefit check` judge alike.
pub struct Judged {
    pub promises: Vec<Value>,
    pub unmarked: Vec<Value>,
    pub unregistered: Vec<Value>,
}

/// Judges every promise and candidate, running the suite's listing once
/// (when a `test` check names a test).
pub fn judge(root: &Path, config: &Config, found: &[Value]) -> Result<Judged, Vec<Value>> {
    let listed = listing(root, config)?;
    let promises = (config.promise.iter())
        .map(|p| status(root, config, p, listed.as_deref()).0)
        .collect();
    let (unmarked, unregistered) = candidates(root, config, found);
    Ok(Judged {
        promises,
        unmarked,
        unregistered,
    })
}

/// The suite's listing, when a promise's `test` check names a test and
/// `[promises] tests` is declared; None otherwise.
fn listing(root: &Path, config: &Config) -> Result<Option<String>, Vec<Value>> {
    let named = config.promise.iter().any(|p| {
        p.checks()
            .iter()
            .any(|&(r, a)| r == "test" && !a.is_empty())
    });
    match &config.promises.tests {
        Some(command) if named => {
            crate::suite::list(root, command, config.promises.tests_limit).map(Some)
        }
        _ => Ok(None),
    }
}

/// Why `p`'s `says` no longer stands at its `source`, the paragraph its line
/// is in, from that line on (anywhere in the file, when it names no line);
/// with `moved_to`, the first `file:line` of its source and `[promises]
/// sources` it stands at now, put in `report`. None while it stands there,
/// or when the source is no file (`truefit check`'s `missing-source`).
fn moved(root: &Path, config: &Config, p: &Promise, report: &mut Value) -> Option<String> {
    let numbered =
        (p.source.rsplit_once(':')).and_then(|(f, l)| Some((f, Some(l.parse::<usize>().ok()?))));
    let (file, line) = numbered.unwrap_or((&p.source, None));
    let read = |file: &str| std::fs::read_to_string(root.join(file)).ok();
    let here = stands(&read(file)?, &p.says);
    let at_source = match line {
        Some(l) => here.iter().any(|&(first, at)| first <= l && l <= at),
        None => !here.is_empty(),
    };
    if at_source {
        return None;
    }
    let globbed = (config.promises.sources.iter()).flat_map(|g| crate::glob::expand(root, g));
    let now = match here.first() {
        Some((_, at)) => Some(format!("{file}:{at}")),
        None => globbed.into_iter().find_map(|f| {
            let (_, at) = *stands(&read(&f)?, &p.says).first()?;
            Some(format!("{f}:{at}"))
        }),
    };
    let why = format!("its `says` no longer stands at {}", p.source);
    Some(match now {
        Some(now) => {
            report["moved_to"] = now.clone().into();
            format!("{why}; it stands at {now}")
        }
        None => format!("{why}, nor anywhere in it or in [promises] sources"),
    })
}

/// One promise's status: `moved` (its `says` no longer stands at its
/// `source`), `kept`, `unchecked` (among others: a test it names
/// the suite does not list), `unreached`, `unbacked` (a model reaches it,
/// but its last check lacks a passing TLC run, an accept trace or a reject
/// trace that breaks it), `unnamed` (all else holds, but a `test` check
/// names no test) or `checked`; and, when `unbacked`, each model that does
/// not back it, with why.
fn status<'p>(
    root: &Path,
    config: &Config,
    p: &'p Promise,
    listed: Option<&str>,
) -> (Value, Vec<(&'p str, String)>) {
    let checks = p.checks();
    let mut report = json!({"name": p.name, "says": p.says, "source": p.source, "check": p.check});
    let mut models = Vec::new();
    let (status, why) = if let Some(why) = moved(root, config, p, &mut report) {
        ("moved", why)
    } else if let Some(kept) = &p.kept {
        crate::kept::judge(root, p, kept.get_ref(), &mut report)
    } else if p.check.is_empty() {
        ("unchecked", "no check keeps it, and it is not kept".into())
    } else if let Some(why) = p
        .cheaper()
        .then(|| crate::kept::why_ended(root, p, config.promises.why_grace_days, &mut report))
        .flatten()
    {
        ("unchecked", why)
    } else if let Some(why) = checks
        .iter()
        .filter(|&&(rung, arg)| rung == "test" && !arg.is_empty())
        .find_map(|&(_, arg)| crate::suite::unlisted(listed, arg))
    {
        ("unchecked", why)
    } else {
        let unreached: Vec<String> = checks
            .iter()
            .filter_map(|&(rung, arg)| match rung {
                "sim" => crate::sim::unreached(root, p.name.get_ref(), config.contract.fresh_days),
                "model" => crate::model::unreached(root, &config.model, arg, p.name.get_ref()),
                // A failure the promise is about cannot be reached through a stand-in that only succeeds.
                "contract" => config
                    .standin
                    .iter()
                    .find(|s| s.name == arg)
                    .and_then(|s| {
                        let globs = config.contract.globs();
                        contract::without_faults(root, s, &s.programs(root, &globs).0)
                    })
                    .map(|(why, _)| format!("`contract {arg}`: stand-in {arg}: {why}")),
                _ => None,
            })
            .collect();
        let unbacked: Vec<(&str, String)> = checks
            .iter()
            .filter(|(rung, _)| *rung == "model")
            .filter_map(|&(_, m)| {
                Some((
                    m,
                    crate::model::unbacked(root, &config.model, m, p.name.get_ref())?,
                ))
            })
            .collect();
        match (unreached.is_empty(), unbacked.is_empty()) {
            (false, _) => ("unreached", unreached.join("; ")),
            (true, false) => {
                let why = unbacked
                    .iter()
                    .map(|(_, w)| w.as_str())
                    .collect::<Vec<_>>()
                    .join("; ");
                models = unbacked;
                ("unbacked", why)
            }
            (true, true) if checks.contains(&("test", "")) => (
                "unnamed",
                "its `test` check names no test, so truefit cannot see one keep it".into(),
            ),
            (true, true) => ("checked", String::new()),
        }
    };
    report["status"] = status.into();
    if !why.is_empty() {
        report["why"] = why.into();
    }
    (report, models)
}

/// Whether two names are one invariant's: alike but for case and punctuation,
/// so `applied-once` is `AppliedOnce`.
pub fn same_name(a: &str, b: &str) -> bool {
    let key = |s: &str| -> String {
        s.chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_lowercase())
            .collect()
    };
    key(a) == key(b)
}

/// Of the candidates `found`, those no mark and no registered promise
/// answers, and those marked `promise` that none registers.
fn candidates(root: &Path, config: &Config, found: &[Value]) -> (Vec<Value>, Vec<Value>) {
    let marks = marks(root);
    let says: Vec<String> = config.promise.iter().map(|p| plain(&p.says)).collect();
    let (mut unmarked, mut unregistered) = (Vec::new(), Vec::new());
    for c in found {
        let text = plain(c["sentence"].as_str().unwrap_or(""));
        if says
            .iter()
            .any(|s| !s.is_empty() && text.contains(s.as_str()))
        {
            continue;
        }
        match marks[c["hash"].as_str().unwrap_or("")]["mark"].as_str() {
            Some("not") => {}
            Some(_) => unregistered.push(c.clone()),
            None => unmarked.push(c.clone()),
        }
    }
    (unmarked, unregistered)
}

/// Every sentence in `[promises] sources` with a promise word, as a candidate.
pub fn sentences(root: &Path, config: &Config) -> Vec<Value> {
    let mut found = Vec::new();
    for glob in &config.promises.sources {
        for file in crate::glob::expand(root, glob) {
            let text = std::fs::read_to_string(root.join(&file)).unwrap_or_default();
            for (line, s) in split(&text) {
                if has_any(&s, WORDS) {
                    let rung = if has_any(&s, CONCURRENT) {
                        "sim and model"
                    } else {
                        "test"
                    };
                    found.push(json!({"source": format!("{file}:{line}"), "sentence": s, "hash": hash(&s), "rung": rung}));
                }
            }
        }
    }
    found
}

/// Records each `<hash> <promise|not>` pair given to `--mark`: of a
/// candidate, or (`not`, with `why`) of a task the history owes.
fn mark(
    root: &Path,
    found: &[Value],
    owed: &[Value],
    pairs: &[&str],
    why: Option<&str>,
) -> Result<(), Vec<Value>> {
    let mut marks = serde_json::Map::new();
    let mut faults = Vec::new();
    for pair in pairs.chunks(2) {
        let (hash, mark) = (pair[0], pair.get(1).copied().unwrap_or(""));
        let candidate = found.iter().find(|c| c["hash"] == hash);
        let task = owed.iter().find(|t| t["evidence"]["hash"] == hash);
        match (candidate, task, mark, why) {
            (Some(c), _, "promise" | "not", _) => {
                let mut m = json!({"mark": mark, "sentence": c["sentence"], "source": c["source"]});
                if let Some(why) = why {
                    m["why"] = why.into();
                }
                marks.insert(hash.into(), m);
            }
            (_, Some(t), "not", Some(why)) if !why.trim().is_empty() => {
                marks.insert(
                    hash.into(),
                    json!({"mark": mark, "why": why, "kind": t["kind"], "summary": t["summary"]}),
                );
            }
            (_, Some(t), _, _) => faults.push(fault(
                format!("`{hash}` is a {} task, marked only `not` with its `--why`", t["kind"].as_str().unwrap_or("")),
                "do the task's steps, or mark it `not` with `--why \"<reason>\"`",
            )),
            (None, None, _, _) => faults.push(fault(
                format!("`{hash}` is no candidate's hash, nor a task's"),
                "mark a hash `truefit promise` or `truefit next` lists: the sentence or the history may have changed since",
            )),
            _ => faults.push(fault(
                format!("`{mark}` is no mark"),
                "mark each candidate `promise` or `not`",
            )),
        }
    }
    if !faults.is_empty() {
        return Err(faults);
    }
    // The old file's marks move where no file holds their hash yet; the
    // new ones are written over any.
    let file = |hash: &str| format!("{MARKS}/{hash}.json");
    let old = host::read(root, OLD_MARKS);
    let moved = old.as_object().into_iter().flatten();
    let moved = moved.filter(|(hash, _)| !root.join(file(hash)).exists());
    for (hash, m) in moved.collect::<Vec<_>>().into_iter().chain(&marks) {
        host::save(root, &file(hash), m)?;
    }
    if root.join(OLD_MARKS).exists() {
        std::fs::remove_file(root.join(OLD_MARKS)).map_err(|e| {
            vec![fault(
                format!("cannot remove {OLD_MARKS}: {e}"),
                format!("remove it: its marks are in {MARKS}/ now"),
            )]
        })?;
    }
    Ok(())
}

/// Every mark, by hash: each file of [`MARKS`] over the old [`OLD_MARKS`]
/// while it exists. The one reader of marks.
pub fn marks(root: &Path) -> Value {
    let mut marks = match host::read(root, OLD_MARKS) {
        Value::Object(m) => m,
        _ => serde_json::Map::new(),
    };
    let files = std::fs::read_dir(root.join(MARKS)).into_iter().flatten();
    for name in files.flatten().map(|e| e.file_name()) {
        let name = name.to_string_lossy();
        if let Some(hash) = name.strip_suffix(".json") {
            let m = host::read(root, &format!("{MARKS}/{name}"));
            if m.is_object() {
                marks.insert(hash.into(), m);
            }
        }
    }
    Value::Object(marks)
}

/// The `model-owed` task, marked or not: in a repo with no `[[model]]`, the
/// concurrent promises held by a check cheaper than `sim` and `model`, but
/// for those whose `why` says no order can break them (`why_forever`);
/// keyed by the hash of their names, so a new one asks again.
fn model_owed(config: &Config) -> Option<Value> {
    let mut names: Vec<&str> = config
        .promise
        .iter()
        .filter(|p| p.kept.is_none() && !p.check.is_empty() && !p.why_forever && p.cheaper())
        .map(|p| p.name.get_ref().as_str())
        .collect();
    if !config.model.is_empty() || names.is_empty() {
        return None;
    }
    names.sort_unstable();
    let hash = hash(&format!("model-owed {}", names.join(" ")));
    Some(json!({
        "kind": "model-owed",
        "summary": format!("{} promises of what runs at once or out of order are held by cheaper checks, and the repo has no model: {}", names.len(), names.join(", ")),
        "files": [CONFIG],
        "evidence": {"promises": names, "hash": hash},
        "steps": format!("Each promise in `evidence` is about an order the system does not choose (`truefit --help`, \"What to model\"), and no model checks it. Write the smallest model of the order they are about: one action per indivisible step, the faults as actions of their own, the promises as invariants by their names (pstack's `/create-formal-verification-skill` writes one, where it is installed). Declare it as a [[model]] in {CONFIG}, give each promise `check` `sim` and `model <name>` (or keep its cheaper check with a `why` that ends), and back it (`truefit next`: `unbacked-model`). When no order can break any of them (each step runs alone under one lock, a single thread), mark the task: `truefit promise --mark {hash} not --why \"<why no order can break any of them>\"`; it is asked again when a new promise of the kind is registered. Commit {CONFIG} and {MARKS}."),
        "accept": "truefit promise",
    }))
}

/// The `unregistered-promise`, `unchecked-promise`, `unreached-promise`,
/// `unbacked-model`, `name-tests` and `model-owed` tasks.
pub fn tasks(root: &Path, config: &Config) -> Result<Vec<Value>, Vec<Value>> {
    let listed = listing(root, config)?;
    let mut tasks = Vec::new();
    let mut unnamed = Vec::new();
    let (unmarked, unregistered) = candidates(root, config, &sentences(root, config));
    if !unmarked.is_empty() || !unregistered.is_empty() {
        tasks.push(json!({
            "kind": "unregistered-promise",
            "summary": format!("{} candidate promises unmarked, {} marked and not registered", unmarked.len(), unregistered.len()),
            "files": [CONFIG, MARKS],
            "evidence": {"unmarked": unmarked, "unregistered": unregistered, "sources": config.promises.sources},
            "steps": format!("For each `unmarked` candidate, read its sentence where it stands (`source`) and mark it: `promise` when it is a promise the system makes about its own behaviour that a run could break (what it never, always, at most, only, within, exactly once does), `not` when it is not (a description, a promise of another system, advice to the reader). Mark them with `truefit promise --mark <hash> promise|not [<hash> <mark>]...`. For each marked `promise` (and each `unregistered`), declare a [[promise]] in {CONFIG}: `name` its invariant as the code, the simulation and the model name it, `says` the sentence (or its part that is the promise) quoted, `source` its file and line, and `check` from the cheapest rung that keeps it (`rung`: one about what runs at once or in an order the system does not choose needs `sim` and `model`); or `kept = \"<why it is not checked>\"`. Commit {CONFIG} and {MARKS}."),
            "accept": "truefit promise",
        }));
    }
    // Each unbacked model, with each promise it does not back and why.
    let mut unbacked: std::collections::BTreeMap<&str, Vec<Value>> = Default::default();
    for p in &config.promise {
        let (s, models) = status(root, config, p, listed.as_deref());
        for (m, why) in models {
            unbacked
                .entry(m)
                .or_default()
                .push(json!({"promise": p.name, "why": why}));
        }
        let kind = match s["status"].as_str() {
            Some("unchecked") => "unchecked-promise",
            Some("unreached") => "unreached-promise",
            Some("unnamed") => {
                unnamed.push(json!({"name": p.name, "says": p.says, "source": p.source}));
                continue;
            }
            _ => continue,
        };
        let steps = if kind == "unchecked-promise" {
            format!(
                "Give promise `{}` its checks in {CONFIG}, from the cheapest rung that keeps it: `test`, `contract <stand-in>`, `sim`, `model <model>`. One about what runs at once or in an order the system does not choose (`truefit --help`, what to model) needs `sim` and `model`: write the simulation's check and the model's invariant by its name; a cheaper check needs its reason in `why`, with its end (`why_until`, or `why_forever` where no order can break it): that no sim or model exists yet is no reason. One no check can keep yet is `kept = \"<why>\"` with the end its reason names (`kept_until`, `kept_while_absent`, `kept_until_issue`), or `kept_forever = true` when no check can ever exist. One whose `kept` ended (its `why` says how) needs its check now; give it a new end only when its reason still holds. One whose `test <name>` the suite does not list (`why`) needs that test, or its check the name the test has now; declare `[promises] tests` where none lists the suite.",
                p.name.get_ref()
            )
        } else {
            format!(
                "Make each check `why` names reach promise `{}`: the simulation checks it by that name in a step's `checked` (in a state it is about; run `truefit sim`), the model's config checks an invariant of that name. Then run the accept command.",
                p.name.get_ref()
            )
        };
        tasks.push(json!({
            "kind": kind,
            "summary": match kind {
                "unchecked-promise" => format!("give {} its check: {}", p.name.get_ref(), s["why"].as_str().unwrap_or("")),
                _ => format!("promise {}: {}", p.name.get_ref(), s["why"].as_str().unwrap_or("")),
            },
            "files": [CONFIG, p.source.split(':').next().unwrap_or("")],
            "evidence": s,
            "steps": steps,
            "accept": "truefit promise",
        }));
    }
    for (m, promises) in unbacked {
        let traces = format!("{}/{m}", crate::model::TRACES);
        tasks.push(json!({
            "kind": "unbacked-model",
            "summary": format!("model {m} does not back {}", promises.iter().filter_map(|p| p["promise"].as_str()).collect::<Vec<_>>().join(", ")),
            "files": [CONFIG, traces],
            "evidence": {"model": m, "promises": promises},
            "steps": format!("A model checks a promise only with TLC passing, a real run it allows and a run that breaks the promise it rejects. Take a real run's records, or a passing seed's (`truefit sim`), check them with `truefit model {m} --trace <file>` until `allowed`, and commit the file under {traces}/accept/. Take a run that breaks the promise (a failing seed's lines, `.truefit/seeds/<seed>.json`, or a run written by hand that does the wrong thing), see it `disallowed`, and commit it under {traces}/reject/. Run `truefit model {m}`: its reject trace must break the promise's invariant. A trace the model answers wrongly is a model too strict or too permissive, or a property too weak: fix the model or the code, never weaken the property. Commit .truefit/."),
            "accept": "truefit promise",
        }));
    }
    if !unnamed.is_empty() {
        tasks.push(json!({
            "kind": "name-tests",
            "summary": format!("{} promises' `test` checks name no test", unnamed.len()),
            "files": [CONFIG],
            "evidence": {"promises": unnamed, "tests": config.promises.tests},
            "steps": format!("For each promise in `evidence`, find the test that breaks when the promise does, or write it and see it fail with the promise broken, and name it in the promise's check, `test <name>[, <name>...]`, by the name the suite lists. Declare `[promises] tests` in {CONFIG}, a command that prints the suite's tests one per line (`cargo test --workspace -- --list`, `swift test list`, `go test -list . ./...`, `uv run -q pytest --collect-only -q`), where none is. Commit {CONFIG} and the tests."),
            "accept": "truefit promise",
        }));
    }
    let marks = marks(root);
    tasks.extend(
        model_owed(config)
            .filter(|t| marks[t["evidence"]["hash"].as_str().unwrap_or("")]["mark"] != "not"),
    );
    Ok(tasks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_match_whole_and_in_any_case() {
        // (sentence, words, matches): English words match whole and in any
        // case; Chinese and Japanese ones match inside a sentence.
        let cases = [
            ("It is NEVER lost.", WORDS, true),
            ("applied exactly-once", "exactly once", true),
            ("Nevermore, everyone.", WORDS, false),
            ("所有模型 100% 本地运行。", WORDS, true),
            ("仅在空闲时执行。", WORDS, true),
            ("結果は必ず保存される。", WORDS, true),
            ("这是一张照片。", WORDS, false),
            ("崩溃后重启，任务不会丢失。", CONCURRENT, true),
            ("再試行しても一度だけ適用される。", CONCURRENT, true),
            ("仅在空闲时执行。", CONCURRENT, false),
        ];
        for (sentence, words, matches) in cases {
            assert_eq!(
                has_any(sentence, words),
                matches,
                "{sentence:?} should match: {matches}"
            );
        }
        assert!(same_name("applied-once", "AppliedOnce"));
        assert!(!same_name("applied-once", "AppliedTwice"));
    }
}
