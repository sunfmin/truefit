//! A kept counterexample: a behaviour TLC found breaking a model's invariant
//! under a config beyond the committed one (deeper bounds, other constants),
//! kept in `.truefit/counterexamples/<model>/<hash>.json` and rerun beside the
//! committed config on every `truefit model`, until it passes or is marked
//! `not`. Its shape is this module's alone; `model` checks, this keeps.

use crate::date;
use crate::host;
use crate::model::Model;
use crate::promise::MARKS;
use serde_json::{Value, json};
use std::path::Path;

/// Where each model's kept counterexamples are: committed.
pub const DIR: &str = ".truefit/counterexamples";

/// One kept counterexample: its hash, its file and its record.
pub struct Kept {
    pub hash: String,
    pub file: String,
    record: Value,
}

impl Kept {
    /// The config's text it was kept under, and the limit.
    pub fn config(&self) -> (&str, u64) {
        let r = &self.record;
        (
            r["config"].as_str().unwrap_or_default(),
            r["limit"].as_u64().unwrap_or(0),
        )
    }
}

/// The hash a kept counterexample is named and marked by: of its config's
/// text and the invariant it breaks.
fn hash(config: &str, invariant: &str) -> String {
    host::digest(format!("{config}\n{invariant}").as_bytes())[..12].to_string()
}

fn file(model: &str, hash: &str) -> String {
    format!("{DIR}/{model}/{hash}.json")
}

/// The invariant a failing check's `error` names, or the error itself.
fn invariant(error: &str) -> &str {
    error
        .strip_prefix("Invariant ")
        .and_then(|e| e.strip_suffix(" is violated."))
        .unwrap_or(error)
}

/// Keeps the failing check `r` of `model` under `config` (the text of
/// `config_file`, within `limit`): answers the record's file.
pub fn keep(
    root: &Path,
    model: &str,
    config_file: &str,
    config: &str,
    limit: u64,
    r: &Value,
) -> Result<String, Vec<Value>> {
    let error = r["error"].as_str().unwrap_or_default();
    let inv = invariant(error);
    let hash = hash(config, inv);
    let file = file(model, &hash);
    let record = json!({
        "model": model,
        "hash": hash,
        "config_file": config_file,
        "config": config,
        "limit": limit,
        "invariant": inv,
        "error": error,
        "behaviour": r["behaviour"],
        "found": date::today(),
        "by": format!("truefit {}", env!("TRUEFIT_VERSION")),
        "last": {"result": "fails", "error": error},
    });
    host::save(root, &file, &record)?;
    Ok(file)
}

/// Model `model`'s kept counterexamples, by hash.
pub fn kept(root: &Path, model: &str) -> Vec<Kept> {
    let dir = format!("{DIR}/{model}");
    let mut names = crate::glob::entries(&root.join(&dir));
    names.sort();
    names
        .into_iter()
        .filter_map(|n| n.strip_suffix(".json").map(String::from))
        .map(|hash| {
            let file = file(model, &hash);
            let record = host::read(root, &file);
            Kept { hash, file, record }
        })
        .filter(|k| k.record["config"].is_string() && k.record["limit"].is_u64())
        .collect()
}

/// Records the rerun `r` of `k` as its `last`, and answers its report:
/// `fails` (with TLC's `error`), `passes`, `timed out` or `broken`; with its
/// `not` mark and why, when marked.
pub fn rerun(root: &Path, k: &Kept, r: &Value) -> Result<Value, Vec<Value>> {
    let mut record = k.record.clone();
    let mut last = json!({"result": r["result"]});
    if r["result"] == "fails" {
        last["error"] = r["error"].clone();
    }
    record["last"] = last;
    host::save(root, &k.file, &record)?;
    let mut report = json!({
        "hash": k.hash,
        "file": k.file,
        "invariant": record["invariant"],
        "result": r["result"],
        "seconds": r["seconds"],
    });
    for f in ["error", "output"] {
        if let Some(v) = r.get(f) {
            report[f] = v.clone();
        }
    }
    let mark = &host::read(root, MARKS)[&k.hash];
    if mark["mark"] == "not" {
        report["mark"] = "not".into();
        report["why"] = mark["why"].clone();
    }
    Ok(report)
}

/// A `counterexample` task for each kept counterexample of `models` that
/// failed when last run, marked or not, each with its `hash`.
pub fn found(root: &Path, models: &[Model]) -> Vec<Value> {
    let mut tasks = Vec::new();
    for m in models.iter().map(|m| &m.name) {
        for k in kept(root, m) {
            let r = &k.record;
            if r["last"]["result"] != "fails" {
                continue;
            }
            let (inv, h) = (r["invariant"].as_str().unwrap_or("?"), &k.hash);
            tasks.push(json!({
                "kind": "counterexample",
                "summary": format!("model {m} breaks {inv} under its kept config {h} ({})", r["config_file"].as_str().unwrap_or("")),
                "files": [k.file],
                "evidence": {"model": m, "hash": h, "invariant": inv, "config": r["config"], "last": r["last"], "behaviour": r["behaviour"], "found": r["found"]},
                "steps": format!("Read the `behaviour` to where `{inv}` breaks: TLC found it under a config beyond the committed one (`config`), so the gate never sees it. It is a bug in the design: fix the code and the model alike, so the model passes under this config too (never weaken `{inv}` to pass); or a modelling error: fix the model. When the owner decides the behaviour is allowed, mark it: `truefit promise --mark {h} not --why \"<the decision, with its issue>\"`. The kept file stays and is rerun on every `truefit model {m}`. Commit .truefit/."),
                "accept": format!("truefit model {m}"),
            }));
        }
    }
    tasks
}

/// The tasks of `found` that no `not` mark answers.
pub fn tasks(root: &Path, models: &[Model]) -> Vec<Value> {
    let marks = host::read(root, MARKS);
    let mut tasks = found(root, models);
    tasks.retain(|t| marks[t["evidence"]["hash"].as_str().unwrap_or("")]["mark"] != "not");
    tasks
}
