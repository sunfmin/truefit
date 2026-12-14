//! `truefit check`: the gate's one fast check of every tie it can judge
//! without the real system. It runs each declared stand-in's cases, looks
//! for stand-ins no contract declares, and judges every promise and
//! candidate, as `contract` and `promise` do (their code, called once each);
//! it runs no real program, no TLC and no simulation, and writes nothing.

use crate::config::{self, CONFIG};
use crate::contract::{self, Survey};
use crate::promise::{self, Judged};
use serde_json::{Value, json};
use std::path::Path;

/// The report of `root`'s ties, and whether nothing in it fails; `Err` is the
/// faults of truefit.toml, or a suite's listing that cannot be had.
pub fn run(root: &Path) -> Result<(Value, bool), Vec<Value>> {
    let config = config::load_or_empty(root)?;
    let survey = contract::survey(root, &config);
    let found = promise::sentences(root, &config);
    let judged = promise::judge(root, &config, &found)?;
    let mut failing = Vec::new();
    let Survey {
        looked,
        found: standins,
        unregistered,
        empty,
        outside,
    } = &survey;
    for (path, glob) in unregistered {
        failing.push(item(
            "no-contract",
            format!("stand-in {path} (found under `{glob}`) has no contract"),
            [path.as_str(), CONFIG],
            format!("declare a [[standin]] in {CONFIG} whose `run` names {path}, with a case for each answer of the real program the system reads (`truefit next`'s `no-contract` task has the steps); a file there that is no stand-in moves out of the stand-in paths"),
        ));
    }
    for glob in empty {
        failing.push(item(
            "empty-path",
            format!("[contract] standins `{glob}` holds no file"),
            [CONFIG],
            "correct the path to where the stand-ins are, or drop it when none is meant to be there",
        ));
    }
    for (name, program) in outside {
        failing.push(item(
            "outside-paths",
            format!("stand-in `{name}` is {program}, which no stand-in path covers, so a stand-in added beside it goes unseen"),
            [program.as_str(), CONFIG],
            format!("add its directory to [contract] standins in {CONFIG}, or move it under tests/standins/"),
        ));
    }
    let globs = &config.contract.globs();
    let mut unchecked = Vec::new();
    let (mut fresh, mut stale) = (Vec::new(), Vec::new());
    for s in &config.standin {
        let report = contract::check_standin(root, s, &config.contract);
        let (program, _) = s.programs(root, globs);
        let now = s.inputs(root, &config.contract);
        if let Err(why) = &now {
            failing.push(item(
                "missing-input",
                format!("stand-in `{}`: {why}", s.name),
                [CONFIG],
                "correct its `inputs` to the files its runs read, or add the file it names",
            ));
        }
        // The judgment `next` makes, but for the installed version: that is read by running it.
        match s.stale(&s.record(root), &now, &config.contract, None) {
            why if why.is_empty() => fresh.push(s.name.clone()),
            why => stale.push(json!({"name": s.name, "why": why, "accept": s.accept()})),
        }
        if report["result"] != "pass" {
            let cases: Vec<&Value> = (report["cases"].as_array().into_iter().flatten())
                .filter(|c| c["result"] != "ran")
                .collect();
            failing.push(item(
                "failing-case",
                format!("stand-in `{}` cannot run every case: {}", s.name, json!(cases)),
                [program.as_str(), CONFIG],
                format!("make stand-in `{}` run each of its cases (`truefit contract` shows each), its file there and executable", s.name),
            ));
            unchecked.push(s.name.clone());
        } else if let Some((why, sha)) = contract::without_faults(root, s, &program) {
            failing.push(item(
                "standin-without-faults",
                format!("stand-in `{}`: {why} (sha256 {})", s.name, sha.unwrap_or_default()),
                [program.as_str(), CONFIG],
                "declare the failures it answers as `faults`, each with a case (`truefit next`'s `standin-without-faults` task has the steps), or `no_faults` with why and its sha256",
            ));
            unchecked.push(s.name.clone());
        }
    }
    let Judged {
        promises,
        unmarked,
        unregistered: marked,
    } = &judged;
    // Every status but `checked` and `kept` fails a promise in a gate.
    let promise_failing: Vec<&Value> = (promises.iter())
        .filter(|p| p["status"] != "checked" && p["status"] != "kept")
        .collect();
    for p in &promise_failing {
        let name = p["name"].as_str().unwrap_or("");
        let source = p["source"].as_str().unwrap_or("");
        let fix = match (p["status"].as_str(), p["moved_to"].as_str()) {
            (Some("moved"), Some(now)) => {
                format!("give its `source` {now}, where its `says` stands now")
            }
            (Some("moved"), None) => format!(
                "re-home it: give its `says` and `source` the sentence, file and line that make the promise now; or remove the [[promise]] from {CONFIG} when the system no longer makes it"
            ),
            _ => {
                "do as `truefit promise` says for its status (`truefit next` has the task's steps)"
                    .into()
            }
        };
        failing.push(item(
            &format!("{}-promise", p["status"].as_str().unwrap_or("")),
            format!("promise `{name}`: {}", p["why"].as_str().unwrap_or("")),
            [CONFIG, source.split(':').next().unwrap_or("")],
            fix,
        ));
    }
    for p in &config.promise {
        let file = p.source().split(':').next().unwrap_or("");
        if file.is_empty() || !root.join(file).is_file() {
            failing.push(item(
                "missing-source",
                format!(
                    "promise `{}`: its source {} is no file here",
                    p.name.get_ref(),
                    p.source()
                ),
                [CONFIG],
                "give its `source` the file and line that make the promise now",
            ));
        }
    }
    for (c, kind) in (unmarked.iter().map(|c| (c, "unmarked-candidate")))
        .chain(marked.iter().map(|c| (c, "unregistered-promise")))
    {
        let source = c["source"].as_str().unwrap_or("");
        let hash = c["hash"].as_str().unwrap_or("");
        let fix = if kind == "unmarked-candidate" {
            format!(
                "read it where it stands, then `truefit promise --mark {hash} promise|not`; register a promise as a [[promise]]"
            )
        } else {
            format!("register it as a [[promise]] in {CONFIG}, its `says` the sentence")
        };
        failing.push(item(
            kind,
            format!("{source}: {}", c["sentence"].as_str().unwrap_or("")),
            [source.split(':').next().unwrap_or(""), CONFIG],
            fix,
        ));
    }
    let registered = standins.len() - unregistered.len();
    let checked = promises.iter().filter(|p| p["status"] == "checked").count();
    let passed = failing.is_empty();
    let next = if !passed {
        let none = if registered == 0 && !standins.is_empty() {
            format!(
                "{} stand-ins found and none has a contract; ",
                standins.len()
            )
        } else {
            String::new()
        };
        format!("{none}fix each of `failing` by its `fix`, then `truefit check` again")
    } else if standins.is_empty()
        && config.standin.is_empty()
        && promises.is_empty()
        && found.is_empty()
    {
        "nothing to check: no stand-in under the paths `looked`, none declared, and no promise or candidate in [promises] sources; a system that drives another program puts its stand-ins in tests/standins/".into()
    } else {
        "nothing: every stand-in found has a contract whose cases run and that answers its faults, and every promise is checked or kept; `truefit next` for what a real run or a model owes".into()
    };
    let next = if stale.is_empty() {
        next
    } else {
        format!(
            "{next}; and {} real runs are stale (`real_runs.stale`): run each one's `accept` where its real program runs, and commit .truefit/",
            stale.len()
        )
    };
    let report = json!({
        "by": format!("truefit {}", env!("TRUEFIT_VERSION")),
        "standins": {
            "looked": looked,
            "found": standins.len(),
            "registered": registered,
            "unregistered": unregistered.iter().map(|(p, _)| p).collect::<Vec<_>>(),
            "declared": config.standin.len(),
            "unchecked": unchecked,
        },
        "real_runs": {
            "fresh": fresh,
            "stale": stale,
            "note": "a stale real run fails no gate (none runs here): `truefit next` gives each as a stale-contract task, done where its real program runs",
        },
        "promises": {
            "sources": config.promises.sources(),
            "registered": promises.len(),
            "checked": checked,
            "failing": promise_failing.len(),
            "candidates": found.len(),
            "unmarked": unmarked.len(),
            "unregistered": marked.len(),
        },
        "failing": failing,
        "next": next,
    });
    Ok((report, passed))
}

/// One thing that fails the check: its kind, what it is, the files to
/// change, and what fixes it.
fn item<const N: usize>(
    kind: &str,
    summary: String,
    files: [&str; N],
    fix: impl Into<String>,
) -> Value {
    json!({"kind": kind, "summary": summary, "files": &files[..], "fix": fix.into()})
}
