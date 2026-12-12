//! A real run's evidence: the contract's inputs it ran, bound by digest, and
//! when its record no longer holds. One judgment, which `check` reads without
//! running anything and `next` reads with the installed version beside it.

use crate::date;
use crate::host::{digest, sha256};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

/// The key in [`Inputs::files`] for the contract's own declaration.
pub const DECLARED: &str = "truefit.toml [[standin]]";

/// What a contract's run reads: its declaration (as truefit reads it, so a
/// comment, a reordering or another contract changes nothing) and each
/// file's SHA-256 by its path under the repo, `absent` for one named and not
/// there.
pub struct Inputs {
    pub files: BTreeMap<String, String>,
    pub digest: String,
}

impl Inputs {
    /// Binds `declared` and the files at `paths` under `root`.
    pub fn bind(root: &Path, declared: &Value, paths: &[String]) -> Inputs {
        let mut files = BTreeMap::new();
        files.insert(
            DECLARED.to_string(),
            digest(declared.to_string().as_bytes()),
        );
        for p in paths {
            let sha = sha256(&root.join(p)).unwrap_or_else(|| "absent".into());
            files.insert(p.clone(), sha);
        }
        let digest = digest(json!(files).to_string().as_bytes());
        Inputs { files, digest }
    }
}

/// Why `record`, the last passing real run, no longer holds for a contract
/// whose inputs are `now` (Err: a declared input is missing, so none can
/// hold): none passed, it binds no inputs (an older truefit wrote it), its
/// inputs changed, it ran elsewhere than `target`, it is older than `fresh_days`, or `installed` (when it was
/// read) is another version. Empty: it holds.
pub fn stale(
    record: &Value,
    now: &Result<Inputs, String>,
    target: Option<&str>,
    installed: Option<&str>,
    today: u64,
    fresh_days: u64,
) -> Vec<String> {
    let mut why = Vec::new();
    if record.is_null() {
        why.push("no real run of it has passed".to_string());
    }
    match now {
        Err(e) => why.push(e.clone()),
        Ok(_) if record.is_null() => {}
        Ok(_) if record["digest"].is_null() => why.push(
            "its record binds no inputs (an older truefit wrote it): run it again, so a change to the stand-in or the contract shows".into(),
        ),
        Ok(now) if record["digest"] != now.digest.as_str() => {
            why.push(format!("its inputs changed since: {}", changed(&record["inputs"], now)))
        }
        Ok(_) => {}
    }
    if let Some(target) = target.filter(|t| !record.is_null() && record["target"] != *t) {
        let ran = record["target"]
            .as_str()
            .map_or("no target".into(), |t| format!("target `{t}`"));
        why.push(format!("it ran on {ran}, not on its target `{target}`"));
    }
    if let Some(passed) = record["date"].as_str() {
        let age = today.saturating_sub(date::days(passed).unwrap_or(0));
        if age > fresh_days {
            why.push(format!(
                "its last real run passed {age} days ago, on {passed}: over fresh_days ({fresh_days})"
            ));
        }
    }
    if let (Some(then), Some(now)) = (record["version"].as_str(), installed)
        && then != now
    {
        why.push(format!(
            "it passed against version {then}; {now} is installed"
        ));
    }
    why
}

/// Which of `then`'s inputs differ from `now`'s, by path.
fn changed(then: &Value, now: &Inputs) -> String {
    let mut paths: Vec<&str> = (now.files.iter())
        .filter(|(p, sha)| then[p.as_str()] != sha.as_str())
        .map(|(p, _)| p.as_str())
        .collect();
    let gone = then.as_object().into_iter().flatten();
    paths.extend(
        gone.filter(|(p, _)| !now.files.contains_key(*p))
            .map(|(p, _)| p.as_str()),
    );
    paths.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs(declared: Value) -> Inputs {
        Inputs::bind(Path::new("/no/such/root"), &declared, &["s".into()])
    }

    #[test]
    fn a_record_holds_while_its_inputs_and_version_are_the_same_and_it_is_young() {
        let now = inputs(json!({"run": ["s"]}));
        let mut record = json!({"digest": now.digest, "inputs": now.files});
        record["date"] = "2026-12-01".into();
        record["version"] = "1.0".into();
        let today = date::days("2026-12-12").unwrap();
        let ok = Ok(inputs(json!({"run": ["s"]})));
        assert!(stale(&record, &ok, None, Some("1.0"), today, 30).is_empty());
        let edited = Ok(inputs(json!({"run": ["t"]})));
        assert_eq!(
            stale(&record, &edited, None, None, today, 30),
            [format!("its inputs changed since: {DECLARED}")]
        );
        assert_eq!(stale(&record, &ok, None, Some("2.0"), today, 30).len(), 1);
        assert_eq!(stale(&record, &ok, None, None, today, 5).len(), 1);
        let missing = Err("its input `x` is missing".to_string());
        assert_eq!(
            stale(&record, &missing, None, None, today, 30),
            ["its input `x` is missing"]
        );
        record["digest"] = Value::Null;
        assert!(stale(&record, &ok, None, None, today, 30)[0].contains("binds no inputs"));
        record["target"] = "a".into();
        let elsewhere = stale(&record, &ok, Some("b"), None, today, 30);
        assert_eq!(elsewhere[1], "it ran on target `a`, not on its target `b`");
    }
}
