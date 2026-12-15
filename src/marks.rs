//! Marks: what an agent or the owner answered, by hash: of a candidate,
//! whether it is a promise; of a task the repo owes, that it is `not` one,
//! with why. Where they are kept, what one holds, which hash takes which,
//! and which tasks they answer.

use crate::fault;
use crate::host;
use serde_json::{Value, json};
use std::path::Path;

/// Where marks are kept, one file per hash, `<hash>.json`: committed. One
/// file each, so two branches marking different hashes never touch one file.
pub const DIR: &str = ".truefit/marks";

/// Where marks were kept before, all in one object by hash: read while it
/// exists, and moved into [`DIR`] by the first `--mark`.
const OLD: &str = ".truefit/promises.json";

/// Every mark, by hash: each file of [`DIR`] over the old [`OLD`]
/// while it exists.
pub fn read(root: &Path) -> Value {
    let mut marks = match host::read(root, OLD) {
        Value::Object(m) => m,
        _ => serde_json::Map::new(),
    };
    let files = std::fs::read_dir(root.join(DIR)).into_iter().flatten();
    for name in files.flatten().map(|e| e.file_name()) {
        let name = name.to_string_lossy();
        if let Some(hash) = name.strip_suffix(".json") {
            let m = host::read(root, &format!("{DIR}/{name}"));
            if m.is_object() {
                marks.insert(hash.into(), m);
            }
        }
    }
    Value::Object(marks)
}

/// The `tasks` no `not` mark answers, each by its `evidence.hash`.
pub fn unanswered(root: &Path, tasks: impl IntoIterator<Item = Value>) -> Vec<Value> {
    let marks = read(root);
    let mut tasks: Vec<Value> = tasks.into_iter().collect();
    tasks.retain(|t| marks[t["evidence"]["hash"].as_str().unwrap_or("")]["mark"] != "not");
    tasks
}

/// Records each `<hash> <promise|not>` pair given to `--mark`: of a
/// candidate, or (`not`, with `why`) of a task the history owes.
pub fn record(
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
    let file = |hash: &str| format!("{DIR}/{hash}.json");
    let old = host::read(root, OLD);
    let moved = old.as_object().into_iter().flatten();
    let moved = moved.filter(|(hash, _)| !root.join(file(hash)).exists());
    for (hash, m) in moved.collect::<Vec<_>>().into_iter().chain(&marks) {
        host::save(root, &file(hash), m)?;
    }
    if root.join(OLD).exists() {
        std::fs::remove_file(root.join(OLD)).map_err(|e| {
            vec![fault(
                format!("cannot remove {OLD}: {e}"),
                format!("remove it: its marks are in {DIR}/ now"),
            )]
        })?;
    }
    Ok(())
}
