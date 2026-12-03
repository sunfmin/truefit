//! `truefit next [--all]`: what to do about the repo's ties, as tasks with
//! evidence, steps and an accept command, in the shape of slimfit's `next`
//! (factorium's `[idle]` files them as issues). Each tie's module says its
//! own tasks; this gathers and counts them.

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
