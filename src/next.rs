//! `truefit next` gathers each tie's tasks for JSON or a ringmaster plan.

use crate::config;
use serde_json::{Value, json};
use std::path::Path;

/// The tasks the ties in `root/truefit.toml` call for: the first, or `all`.
pub fn run(root: &Path, all: bool) -> Result<Value, Vec<Value>> {
    let config = config::load(root)?;
    let (mut tasks, mut notes) = crate::contract::tasks(root, &config);
    tasks.extend(crate::sim::tasks(root));
    let (stale, unseen) = crate::model::tasks(root, &config.model);
    tasks.extend(stale);
    notes.extend(unseen);
    tasks.extend(crate::promise::tasks(root, &config)?);
    let (owed, unseen) = crate::history::tasks(root, &config);
    tasks.extend(owed);
    notes.extend(unseen);
    let mut counts = serde_json::Map::new();
    for t in &tasks {
        let n = counts
            .entry(t["kind"].as_str().unwrap_or(""))
            .or_insert(json!(0));
        *n = json!(n.as_u64().unwrap_or(0) + 1);
    }
    let next = match (tasks.is_empty(), all) {
        (true, _) => {
            "nothing: every declared stand-in's contract is fresh or agrees in a real run here, and declares its faults, none is without one, no kept seed fails, no kept counterexample of a model fails, no model's covered code changed since its commit, every promise is registered, checked, reached and backed, and no file fixed often nor failing seed owes one"
        }
        (false, true) => "do each task by its steps, then run its accept command and commit",
        (false, false) => "do the task by its steps, then run its accept command and commit",
    };
    let mut answer = json!({
        "by": format!("truefit {}", env!("TRUEFIT_VERSION")),
        "counts": counts,
        "next": next,
        "notes": notes,
    });
    if all {
        answer["tasks"] = tasks.into();
    } else {
        answer["task"] = tasks.into_iter().next().unwrap_or(Value::Null);
    }
    Ok(answer)
}

/// Format the same tasks as `--all`. Work on one stand-in or model shares
/// its run and record, so each such task follows the previous one.
pub fn plan(all: &Value) -> String {
    let mut plan = String::new();
    let mut last = std::collections::BTreeMap::new();
    for (i, task) in all["tasks"].as_array().unwrap().iter().enumerate() {
        let kind = task["kind"].as_str().unwrap();
        let name = format!("truefit-{kind}-{}", i + 1);
        plan.push_str(&format!("=== {name}\n"));
        // A comma or newline cannot be quoted in a files header. Keep
        // the full list in the text, with JSON escaping for arbitrary paths.
        let files = task["files"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .filter(|p| !p.is_empty() && p.trim() == *p && !p.contains([',', '\r', '\n']))
            .collect::<Vec<_>>()
            .join(", ");
        if !files.is_empty() {
            plan.push_str(&format!("files: {files}\n"));
        }
        let evidence = &task["evidence"];
        let subject = ["standin", "model"]
            .into_iter()
            .find_map(|key| Some((key, evidence[key].as_str()?)));
        if let Some(previous) = subject.and_then(|key| last.insert(key, name)) {
            plan.push_str(&format!("after: {previous}\n"));
        }
        // A line in a path, diagnostic or other input must not start a task.
        let line = |key: &str| task[key].as_str().unwrap().replace(['\r', '\n'], " ");
        plan.push_str(&format!(
            "kind: {kind}\n\nRead `truefit --help` first, then inspect {}.\n\n\
             truefit reported “{}”.\n\nEvidence (JSON)\n{evidence}\n\n{}\n\n\
             Run `{}` and confirm this finding is resolved.\n\n",
            task["files"],
            line("summary"),
            line("steps"),
            line("accept")
        ));
    }
    plan
}
