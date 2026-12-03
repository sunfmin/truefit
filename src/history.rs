//! Promises a repo's history says it owes: a file fixed often whose code no
//! registered promise's check covers (`fixed-often`), and a kept failing
//! seed whose invariant no promise names (`failing-seed-promise`).

use crate::config::{CONFIG, Config};
use crate::host;
use crate::promise::{MARKS, same_name};
use crate::prose::{has_any, hash};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The words of a fix commit's subject, or of the issue's title it names.
const FIX: &str = "fix, fixes, fixed, fixing, bug, bugs, race, races, racy, duplicate, duplicates, duplicated, lost";

/// The tasks the history owes that no `not` mark answers, and notes on
/// what was not looked for.
pub fn tasks(root: &Path, config: &Config) -> (Vec<Value>, Vec<String>) {
    let marks = crate::promise::marks(root);
    let (mut owed, mut notes) = found(root, config);
    owed.retain(|t| marks[t["evidence"]["hash"].as_str().unwrap_or("")]["mark"] != "not");
    // Only a model's `covers` or the simulation's code can cover a file:
    // without either, the task could end only in a `not` mark.
    let often = owed.iter().filter(|t| t["kind"] == "fixed-often").count();
    if config.model.is_empty() && config.sim.is_none() && often > 0 {
        let p = &config.promises;
        notes.push(format!(
            "{often} files were changed by {} or more fixes in {} days, and no check here can cover a file: they are asked as `fixed-often` once {CONFIG} declares a [[model]] or [sim]",
            p.fixed_often, p.history_days
        ));
        owed.retain(|t| t["kind"] != "fixed-often");
    }
    (owed, notes)
}

/// Every task the history owes, marked or not, each with its `hash`.
pub fn found(root: &Path, config: &Config) -> (Vec<Value>, Vec<String>) {
    let mut notes = Vec::new();
    let mut owed = match fixed_often(root, config) {
        Some(tasks) => tasks,
        None => {
            notes.push(format!(
                "{} is in no git repo: files fixed often are not looked for",
                root.display()
            ));
            vec![]
        }
    };
    owed.extend(failing_seeds(root, config));
    (owed, notes)
}

/// Whether an issue's title is a fit's task (`truefit 0.1.26 fixed-often: ...`,
/// `slimfit deepen: ...`): truefit's, slimfit's or docfit's work on the repo,
/// whatever words the task's summary has.
fn fit_task(title: &str) -> bool {
    let re =
        regex_lite::Regex::new(r"^(truefit|slimfit|docfit)( \d[\w.+-]*)? [a-z][a-z-]*: ").unwrap();
    re.is_match(title)
}

/// Whether a commit's subject lands a fit's task (`Land <checkout>#N: <task>`).
fn fit_landing(subject: &str) -> bool {
    subject
        .strip_prefix("Land ")
        .and_then(|s| s.split_once(": "))
        .is_some_and(|(issue, title)| issues(issue).len() == 1 && fit_task(title))
}

/// The issues a message names (`#12`, `<checkout>#30`).
fn issues(message: &str) -> Vec<String> {
    let re = regex_lite::Regex::new(r"[\w.-]*#\d+").unwrap();
    re.find_iter(message).map(|m| m.as_str().into()).collect()
}

/// Each issue's title, as the subject that lands it gives it (`Land <checkout>#30: <title>`).
fn titles(root: &Path) -> BTreeMap<String, String> {
    let mut titles = BTreeMap::new();
    for subject in host::git(root, &["log", "--format=%s"])
        .unwrap_or_default()
        .lines()
    {
        if let Some((head, title)) = subject.split_once(": ")
            && let Some(issue) = issues(head).pop()
        {
            titles.entry(issue).or_insert_with(|| title.to_string());
        }
    }
    titles
}

/// Whether `file` is the system's code: not under a dot or test directory,
/// nor Markdown, JSON, a lockfile or text, nor truefit's own (`truefit.toml`,
/// a model's spec, config and the files beside them).
fn code(file: &str, config: &Config) -> bool {
    let ext = file.rsplit_once('.').map_or("", |(_, e)| e);
    file != CONFIG
        && !crate::model::owns(&config.model, file)
        && !file
            .rsplit('/')
            .skip(1)
            .any(|p| p.starts_with('.') || ["tests", "test", "testdata", "__tests__"].contains(&p))
        && !["md", "json", "lock", "txt"].contains(&ext)
}

/// The files a registered promise's check covers: a model's `covers`, the simulation's code.
fn covered(root: &Path, config: &Config) -> Vec<String> {
    let mut files = Vec::new();
    for (rung, arg) in config.promise.iter().flat_map(|p| p.checks()) {
        match (rung, &config.sim) {
            ("model", _) => files.extend(crate::model::files(&config.model, arg).map(String::from)),
            ("sim", Some(sim)) => {
                files.extend(sim.run.iter().filter(|f| root.join(f).is_file()).cloned());
                files.extend(sim.code.iter().flat_map(|g| crate::glob::expand(root, g)));
            }
            _ => {}
        }
    }
    files
}

/// The `fixed-often` tasks, or None outside a git repo.
fn fixed_often(root: &Path, config: &Config) -> Option<Vec<Value>> {
    host::git(root, &["rev-parse", "--show-toplevel"])?;
    let days = config.promises.history_days;
    let since = format!("--since={days}.days");
    let log = host::git(
        root,
        &[
            "log",
            &since,
            "--no-merges",
            "--relative",
            "--format=%x1e%H%x1f%B%x1f",
            "--name-only",
        ],
    )?;
    let titles = titles(root);
    let covered = covered(root, config);
    // Each file: each fix commit with the fix it serves, newest first.
    let mut files: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for commit in log.split('\x1e').skip(1) {
        let mut parts = commit.splitn(3, '\x1f');
        let (sha, message, names) = (parts.next()?, parts.next()?, parts.next()?);
        let subject = message.lines().next().unwrap_or("");
        let named = issues(message);
        let fix_title = |t: &String| has_any(t, FIX) && !fit_task(t);
        let fix = match (fit_landing(subject), has_any(subject, FIX)) {
            (true, _) => None,
            (false, true) => Some(named.first().cloned().unwrap_or(sha.into())),
            (false, false) => named
                .into_iter()
                .find(|i| titles.get(i).is_some_and(fix_title)),
        };
        for file in names.lines().filter(|f| !f.is_empty()) {
            let fixes = files.entry(file.into()).or_default();
            if let Some(fix) = &fix {
                fixes.push(json!({"commit": sha, "subject": subject, "fix": fix}));
            }
        }
    }
    let least = config.promises.fixed_often;
    let mut tasks: Vec<(usize, Value)> = Vec::new();
    for (file, commits) in files {
        let fixes: BTreeSet<&str> = commits.iter().filter_map(|c| c["fix"].as_str()).collect();
        let n = fixes.len();
        let is_covered = covered.iter().any(|c| c.trim_start_matches("./") == file);
        if n < least || !code(&file, config) || !root.join(&file).is_file() || is_covered {
            continue;
        }
        // Keyed by the newest fix: only a new fix is new evidence for a mark.
        let newest = commits[0]["commit"].as_str().unwrap_or("");
        let hash = hash(&format!("fixed-often {file} {newest}"));
        tasks.push((n, json!({
            "kind": "fixed-often",
            "summary": format!("{file} was changed by {n} fixes in {days} days, and no registered promise's check covers it"),
            "files": [file, CONFIG],
            "evidence": {"file": file, "fixes": n, "commits": commits, "history_days": days, "hash": hash},
            "steps": format!("Read each fix's commits (`git show <commit>`) where they change {file}: what did the fixes make the system keep that it broke before (an order of steps, at most once, a state it must never reach)? When they keep a promise, find the sentence that makes it (SPEC, README, ADRs; write one where none does) and register it as a [[promise]] in {CONFIG}, its checks from the ladder (`truefit --help`), and tie the check to this file: a `model`'s `covers` naming the functions it stands for, or `[sim] code` holding the file. When the fixes keep no promise (unrelated slips, a build, a message), or the promise's check is a `test` or `contract` (whose code truefit cannot see), mark it: `truefit promise --mark {hash} not --why \"<why: the promise it is, or why none>\"`; it is asked again when a new fix changes {file}. Commit {CONFIG} and {MARKS}."),
            "accept": "truefit promise",
        })));
    }
    tasks.sort_by_key(|a| std::cmp::Reverse(a.0));
    Some(tasks.into_iter().map(|(_, t)| t).collect())
}

/// The `failing-seed-promise` tasks: one per invariant that kept seeds
/// break and no registered promise names.
fn failing_seeds(root: &Path, config: &Config) -> Vec<Value> {
    let mut by: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (seed, inv) in crate::sim::failing(root) {
        if !config
            .promise
            .iter()
            .any(|p| same_name(p.name.get_ref(), &inv))
        {
            by.entry(inv).or_default().push(seed);
        }
    }
    by.into_iter().map(|(inv, seeds)| {
        let hash = hash(&format!("failing-seed-promise {inv}"));
        let mut files = vec![CONFIG.to_string()];
        files.extend(seeds.iter().map(|s| crate::sim::file(s)));
        json!({
            "kind": "failing-seed-promise",
            "summary": format!("kept seed {} breaks invariant {inv}, which no registered promise names", seeds.join(", ")),
            "files": files,
            "evidence": {"invariant": inv, "seeds": seeds, "hash": hash},
            "steps": format!("Invariant `{inv}` fails on a kept seed: which promise of the system does it check? Find the sentence that makes it (SPEC, README, ADRs; write one where none does) and register it as a [[promise]] in {CONFIG} named `{inv}`, its checks from the ladder (`truefit --help`); or, when a registered promise is the one it checks, name the invariant by that promise's name in the simulation (and the model). So the seed's fix is tied to the promise it keeps. When the invariant is no promise of the system (a check of the simulation's own), mark it: `truefit promise --mark {hash} not --why \"<why>\"`. Commit {CONFIG} and {MARKS}."),
            "accept": "truefit promise",
        })
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_is_no_dot_or_test_directory_nor_docs_nor_truefits_own_and_a_model_check_covers_its_files()
     {
        let config: Config = toml::from_str(
            "[[model]]\nname = \"m\"\nspec = \"M.tla\"\nconfig = \"M.cfg\"\ncovers = [{ action = \"A\", file = \"a.rs\", function = \"f\" }]\n[[model]]\nname = \"w\"\nspec = \"./models/W.tla\"\nconfig = \"models/W.cfg\"\n[[promise]]\nname = \"p\"\nsays = \"s\"\nsource = \"x:1\"\ncheck = [\"model m\"]\n",
        )
        .unwrap();
        for yes in [
            "src/a.rs",
            "a.awk",
            "gate.sh",
            "src/B.tla",
            "lib/models/x.rs",
        ] {
            assert!(code(yes, &config), "{yes}");
        }
        for not in [
            "tests/a.rs",
            "a/test/b.rs",
            ".github/a.rs",
            ".truefit/promises.json",
            ".truefit/marks/05179d17e41d.json",
            "README.md",
            "Cargo.lock",
            "truefit.toml",
            "M.tla",
            "Other.cfg",
            "models/W.tla",
            "models/WRun.cfg",
            "models/worktrees.sh",
        ] {
            assert!(!code(not, &config), "{not}");
        }
        assert_eq!(covered(Path::new("."), &config), vec!["a.rs"]);
    }

    #[test]
    fn a_fits_task_lands_no_fix_whatever_its_words() {
        for fit in [
            "Land fixture#7: truefit 0.1.26 fixed-often: truefit.toml was changed by 2 fixes",
            "Land fixture#8: slimfit deepen: src/sim.rs: 400 lines",
            "Land fixture#9: docfit 0.1.13 over-budget: a lost paragraph",
            "Land fixture#3: truefit 0.1.26+4.gabc unbacked-model: lost-answer-lands-again",
        ] {
            assert!(fit_landing(fit), "{fit}");
        }
        for not in [
            "Land fixture#5: A charge sent twice is a duplicate",
            "Land fixture#5: truefit drops a lost answer",
            "Fix truefit 0.1.26 fixed-often: a race",
            "truefit 0.1.26 fixed-often: x (fixture#3)",
        ] {
            assert!(!fit_landing(not), "{not}");
        }
    }
}
