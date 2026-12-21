//! `truefit contract`: each declared stand-in and its real program answer the
//! same cases alike.

use crate::config::{CONFIG, Config, load};
use crate::date;
use crate::evidence::{self, Inputs};
use crate::fault;
use crate::host::{TimedOut, bounded, find, quiet, read, scratch, startable, write};
use crate::target::{self, Target};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

const PARTS: [&str; 4] = ["exit", "stdout", "stderr", "files"];

/// `[contract]`: where the repo's stand-ins live, and how long a real run stays fresh.
#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub standins: Option<Vec<String>>,
    pub fresh_days: u64,
    /// Seconds a `ready` or `version` command may take before it is killed.
    pub fact_limit: u64,
    /// Seconds `next`'s real run of a stale contract, or a run on a target, may take before it is killed.
    pub real_limit: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            standins: None,
            fresh_days: 30,
            fact_limit: 10,
            real_limit: 300,
        }
    }
}

impl Settings {
    /// Every path stand-ins are looked for under: `standins`, then each of
    /// [`DEFAULT_STANDINS`] it does not name.
    pub fn globs(&self) -> Vec<String> {
        let declared = self.standins.as_deref().unwrap_or_default();
        let defaults = DEFAULT_STANDINS.iter().map(|g| g.to_string());
        let defaults = defaults.filter(|g| !declared.contains(g));
        declared.iter().cloned().chain(defaults).collect()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Standin {
    pub name: String,
    pub run: Vec<String>,
    pub real: Vec<String>,
    #[serde(default)]
    needs: String,
    #[serde(default)]
    ready: Vec<String>,
    #[serde(default)]
    pub version: Vec<String>,
    #[serde(default = "default_compare")]
    compare: Vec<String>,
    #[serde(default)]
    normalise: Vec<Normalise>,
    #[serde(default)]
    case: Vec<Case>,
    /// The failures it can answer, each held by a case whose `fault` names it.
    #[serde(default)]
    pub faults: Vec<String>,
    /// The variable that tells the stand-in which fault to answer.
    #[serde(default = "default_fault_env")]
    fault_env: String,
    /// Why it answers no fault, kept while the stand-in is the one hashed.
    pub no_faults: Option<NoFaults>,
    /// Globs of further files its runs read (a module its wrapper loads):
    /// inputs of its real run beside the files it names.
    #[serde(default)]
    inputs: Vec<String>,
    /// The label of the machine its real run is verified on (the user's
    /// targets file says how to reach it): a record from elsewhere is stale.
    pub target: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoFaults {
    pub why: String,
    pub sha256: String,
}

fn default_compare() -> Vec<String> {
    vec!["exit".into(), "stdout".into()]
}

fn default_fault_env() -> String {
    "TRUEFIT_FAULT".into()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Normalise {
    pattern: String,
    replace: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    name: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    stdin: String,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    dir: Option<String>,
    #[serde(default)]
    files: Vec<String>,
    /// The fault it holds: the stand-in runs told to answer it.
    fault: Option<String>,
    /// Must succeed for the real side to run it; else it is not run, with `needs`.
    #[serde(default)]
    ready: Vec<String>,
    #[serde(default)]
    needs: String,
}

/// What one side answered to one case, after normalisation.
#[derive(Serialize, PartialEq, Debug)]
struct Answer {
    exit: Option<i32>,
    stdout: String,
    stderr: String,
    files: BTreeMap<String, Option<String>>,
}

/// Runs the contracts declared in `root/truefit.toml`: against the stand-ins
/// alone, or with `real` against the stand-ins and their real programs.
/// Answers the report and whether every stand-in passed; `Err` is the faults.
pub fn run(
    root: &Path,
    real: Option<(Option<&str>, Option<&str>, bool)>,
) -> Result<(Value, bool), Vec<Value>> {
    let config = load(root)?;
    let how = match real {
        Some((_, Some(on), _)) => Some(Real::On(on, target::find(root, on)?)),
        Some((_, None, true)) => Some(Real::There),
        Some(_) => Some(Real::Here),
        None => None,
    };
    let real = real.map(|(name, _, _)| name);
    let (standins, settings) = (config.standin, config.contract);
    if standins.is_empty() && !matches!(real, Some(Some(_))) {
        return Ok((
            json!({"standins": [], "checked": 0, "next": nothing_declared(&settings)}),
            true,
        ));
    }
    let chosen: Vec<&Standin> = match real {
        Some(Some(name)) => match standins.iter().find(|s| s.name == name) {
            Some(s) => vec![s],
            None => {
                return Err(vec![fault(
                    format!("no stand-in `{name}` in {CONFIG}"),
                    format!("declare it as a [[standin]] in {CONFIG}, or name one that is"),
                )]);
            }
        },
        _ => standins.iter().collect(),
    };
    let mut reports = Vec::new();
    let mut next = Vec::new();
    for s in chosen {
        let report = if let Some(how) = &how {
            check_real(root, s, &settings, how)
        } else {
            check_standin(root, s, &settings)
        };
        match report["result"].as_str() {
            Some("pass") => {}
            Some("not run") => next.push(format!(
                "give `{}` what it needs ({}), then `truefit contract --real {}`",
                s.real[0], report["needs"].as_str().unwrap_or(""), s.name
            )),
            _ if real.is_some() => next.push(format!(
                "make stand-in `{0}` answer as `{1}` does in each differing case, then `truefit contract --real {0}`",
                s.name, s.real[0]
            )),
            _ => next.push(format!(
                "make stand-in `{0}` run each of its cases, then `truefit contract`",
                s.name
            )),
        }
        reports.push(report);
    }
    let passed = next.is_empty();
    if passed {
        next.push(if real.is_some() {
            "commit .truefit/: the real run's record, its date, version and inputs".into()
        } else {
            "nothing; `truefit contract --real` where the real programs run".into()
        });
    }
    Ok((
        json!({"standins": reports, "checked": reports.len(), "next": next.join("; ")}),
        passed,
    ))
}

/// `next` when no stand-in is declared: it passes, so a gate keeps the step
/// for the first one, but says it checked nothing.
fn nothing_declared(settings: &Settings) -> String {
    let mut next = format!(
        "no stand-in is declared in {CONFIG}, so this checks nothing; a system that drives another program (a CLI, a store, a network service) declares each as a [[standin]], and where they live as [contract] standins (`truefit --help`, \"truefit contract\")"
    );
    if settings.standins.is_none() {
        next.push_str(
            "; with no [contract] standins, `truefit check` looks for stand-ins without a contract only in its default places",
        );
    }
    next
}

/// What is wrong in the declared stand-ins: each fault with its fix.
pub fn faults(standins: &[Standin]) -> Vec<Value> {
    let mut faults = Vec::new();
    for (i, s) in standins.iter().enumerate() {
        let n = &s.name;
        if standins[..i].iter().any(|t| &t.name == n) {
            faults.push(fault(
                format!("stand-in `{n}` is declared twice"),
                "give each [[standin]] its own name",
            ));
        }
        if s.run.is_empty() || s.real.is_empty() {
            faults.push(fault(
                format!("stand-in `{n}` lacks `run` or `real`"),
                "declare both as command lines, e.g. run = [\"tests/fake-git\"], real = [\"git\"]",
            ));
        }
        if s.case.is_empty() {
            faults.push(fault(format!("stand-in `{n}` has no case"), format!("declare its contract as [[standin.case]] entries: every answer of `{}` the system reads", s.real.first().map_or("", |r| r))));
        }
        for f in s
            .faults
            .iter()
            .filter(|f| !s.case.iter().any(|c| c.fault.as_ref() == Some(f)))
        {
            faults.push(fault(
                format!("stand-in `{n}` declares fault `{f}` that no case holds"),
                format!("declare a [[standin.case]] with fault = \"{f}\" whose real side fails as `{}` does", s.real.first().map_or("", |r| r)),
            ));
        }
        for (c, f) in s
            .case
            .iter()
            .filter_map(|c| Some((&c.name, c.fault.as_ref()?)))
            .filter(|(_, f)| !s.faults.contains(f))
        {
            faults.push(fault(
                format!("stand-in `{n}`: case `{c}` holds fault `{f}`, not in its `faults`"),
                format!("add \"{f}\" to its faults, or name one that is"),
            ));
        }
        if s.no_faults.is_some() && !s.faults.is_empty() {
            faults.push(fault(
                format!("stand-in `{n}` declares faults and no_faults"),
                "drop no_faults: it declares faults",
            ));
        }
        for p in s.compare.iter().filter(|p| !PARTS.contains(&p.as_str())) {
            faults.push(fault(
                format!("stand-in `{n}` compares `{p}`"),
                format!("compare only {}", PARTS.join(", ")),
            ));
        }
        for r in s
            .normalise
            .iter()
            .filter(|r| regex_lite::Regex::new(&r.pattern).is_err())
        {
            faults.push(fault(
                format!(
                    "stand-in `{n}`: normalise pattern `{}` is not a regex",
                    r.pattern
                ),
                "correct the pattern",
            ));
        }
    }
    faults
}

/// Runs every case of `s` against the stand-in alone: its report, `result`
/// pass or fail (a case it cannot run).
pub fn check_standin(root: &Path, s: &Standin, settings: &Settings) -> Value {
    let rules = &s.rules();
    let (at, program, _) = s.places(root, &settings.globs());
    let standin = Some((&*program, &*s.fault_env));
    let mut ok = true;
    let cases: Vec<Value> = s
        .case
        .iter()
        .map(
            |c| match answer(root, (&s.run, at), standin, c, rules, None) {
                Ok(_) => json!({"case": c.name, "result": "ran"}),
                Err(e) => {
                    ok = false;
                    json!({"case": c.name, "result": "cannot run", "fault": e})
                }
            },
        )
        .collect();
    json!({"name": s.name, "result": if ok { "pass" } else { "fail" }, "cases": cases,
           "real_run": read(root, &record_file(&s.name))})
}

/// The real run of `s` here, writing nothing; Err is the report of one not
/// run at all. Past `deadline` (the instant and the
/// `real_limit` it is) it is killed, not run.
fn real_run(
    root: &Path,
    s: &Standin,
    settings: &Settings,
    deadline: Option<(Instant, u64)>,
) -> Result<Run, Value> {
    let limit = settings.fact_limit;
    let not_run = |why| not_run(s, why);
    if find(root, &s.real[0]).is_none() {
        return Err(not_run(format!("`{}` is not found here", s.real[0])));
    }
    ready(root, &s.ready, limit).map_err(not_run)?;
    let rules = &s.rules();
    let (run_at, program, real_at) = s.places(root, &settings.globs());
    let standin = Some((&*program, &*s.fault_env));
    let at = deadline.map(|(at, _)| at);
    let mut ok = true;
    let mut cases = Vec::new();
    let mut unrun = Vec::new();
    for c in &s.case {
        if let Err(why) = ready(root, &c.ready, limit) {
            let needs = if c.needs.is_empty() {
                why.clone()
            } else {
                c.needs.clone()
            };
            cases.push(json!({"case": c.name, "result": "not run", "why": why, "needs": needs}));
            unrun.push(needs);
            continue;
        }
        let (stand, real) = (
            answer(root, (&s.run, run_at), standin, c, rules, at),
            answer(root, (&s.real, real_at), None, c, rules, at),
        );
        if let Some((at, secs)) = deadline
            && Instant::now() >= at
        {
            return Err(not_run(format!(
                "its real run passed [contract] real_limit ({secs} s) and was killed"
            )));
        }
        let case = match (stand, real) {
            (Ok(a), Ok(b)) => {
                let differ = differ(&s.compare, &a, &b);
                ok &= differ.is_empty();
                if differ.is_empty() {
                    json!({"case": c.name, "result": "agree"})
                } else {
                    json!({"case": c.name, "result": "differ", "differ": differ, "standin": a, "real": b})
                }
            }
            (a, b) => {
                ok = false;
                let (a, b) = (a.err(), b.err());
                json!({"case": c.name, "result": "cannot run", "standin": a, "real": b})
            }
        };
        cases.push(case);
    }
    let mut report =
        json!({"name": s.name, "result": if ok { "pass" } else { "fail" }, "cases": cases});
    // A case not run here is never a pass: the run is not run, and records nothing.
    if ok && !unrun.is_empty() {
        report["result"] = "not run".into();
        report["needs"] = unrun.join("; ").into();
    }
    Ok(Run::of(report))
}

/// The report of `s`'s real run not run, for `why`, with what it `needs`.
fn not_run(s: &Standin, why: String) -> Value {
    let needs = if s.needs.is_empty() {
        format!("`{}` on PATH", s.real[0])
    } else {
        s.needs.clone()
    };
    json!({"name": s.name, "result": "not run", "why": why, "needs": needs})
}

/// The real run of `s` on the target `label` (`t`), through its `via`, with
/// the inputs `now` as they are here, and the version it found there; Err is
/// the not-run report of one that did not run there, as asked, on them.
fn there(
    root: &Path,
    s: &Standin,
    settings: &Settings,
    (label, t): (&str, &Target),
    now: &Inputs,
) -> Result<(Run, Result<Option<String>, String>), Value> {
    let not_there = |why: String| not_run(s, format!("on target `{label}`: {why}"));
    let files: Vec<String> = (now.files.keys())
        .filter(|f| *f != evidence::DECLARED)
        .cloned()
        .chain([CONFIG.to_string()])
        .collect();
    let report = (t.run_there(root, &files, &s.name, settings.real_limit)).map_err(not_there)?;
    if let Some(why) = t.refuse(&report, &now.digest) {
        return Err(not_there(why));
    }
    if report["cases"].is_null() {
        return Err(not_there(report["why"].as_str().unwrap_or("").into()));
    }
    let version = Ok(report["there"]["version"].as_str().map(String::from));
    Ok((Run::of(report), version))
}

/// A real run that ran: its report (`result` pass, fail or not run, and its
/// cases), the cases that differ, and why each case not run or failing to run.
struct Run {
    report: Value,
    differing: Vec<Value>,
    blocked: Vec<String>,
}

impl Run {
    /// The run its report tells of, here or on a target.
    fn of(report: Value) -> Run {
        let cases = report["cases"].as_array().cloned().unwrap_or_default();
        let differing = cases
            .iter()
            .filter(|c| c["result"] == "differ")
            .cloned()
            .collect();
        let blocked =
            (cases.iter()).filter(|c| c["result"] == "not run" || c["result"] == "cannot run");
        let blocked = blocked.map(|c| {
            let how = if c["result"] == "not run" {
                "needs"
            } else {
                "cannot run:"
            };
            let said: Vec<&str> = [&c["needs"], &c["standin"], &c["real"]]
                .iter()
                .filter_map(|v| v.as_str())
                .collect();
            format!(
                "case {} {how} {}",
                c["case"].as_str().unwrap_or(""),
                said.join("; ")
            )
        });
        let blocked = blocked.collect();
        Run {
            report,
            differing,
            blocked,
        }
    }
}

/// Each differing case's name, and the parts of it that differ.
fn parts(differing: &[Value]) -> Value {
    let parts = differing.iter().map(|c| {
        (
            c["case"].as_str().unwrap_or("").to_string(),
            c["differ"].clone(),
        )
    });
    Value::Object(parts.collect())
}

/// Where a real run runs: here (on the contract's `target` only when it is
/// this host), on a named target (`--on`), or here for a run `--on` asked
/// for, writing nothing (`--there`).
pub enum Real<'a> {
    Here,
    On(&'a str, Target),
    There,
}

/// Which target `s`'s real run, asked for `how`, runs on, by its label, and
/// whether it may: Err is the not-run report. A target only ever runs a
/// contract by `--on`: never by the repo's word alone.
fn target_of<'a>(
    root: &Path,
    s: &'a Standin,
    how: &'a Real,
) -> Result<Option<(&'a str, Option<Target>)>, Value> {
    match (how, s.target.as_deref()) {
        (Real::There, _) | (Real::Here, None) => Ok(None),
        (Real::On(on, _), Some(declared)) if declared != *on => Err(not_run(
            s,
            format!("its target is `{declared}`: a run on `{on}` is no evidence for it"),
        )),
        (Real::On(on, t), _) => Ok(Some((*on, Some(t.clone())))),
        (Real::Here, Some(declared)) => match target::find(root, declared) {
            Ok(t) if t.is_here() => Ok(Some((declared, None))),
            _ => Err(not_run(
                s,
                format!(
                    "its target is `{declared}`, and this host is not it: `truefit contract --real {} --on {declared}`",
                    s.name
                ),
            )),
        },
    }
}

fn check_real(root: &Path, s: &Standin, settings: &Settings, how: &Real) -> Value {
    let before = match s.inputs(root, settings) {
        Ok(inputs) => inputs,
        Err(why) => return not_run(s, why),
    };
    let target = match target_of(root, s, how) {
        Ok(target) => target,
        Err(not_run) => return not_run,
    };
    let ran = match &target {
        Some((label, Some(t))) if t.remote() => there(root, s, settings, (label, t), &before),
        Some((label, Some(t))) if !t.is_here() => Err(not_run(
            s,
            format!(
                "target `{label}` is reached by no `via`, and this host ({}) is not its host `{}`",
                target::here(),
                t.host
            ),
        )),
        _ => real_run(root, s, settings, None)
            .map(|run| (run, version(root, s, settings.fact_limit))),
    };
    // What `--on` reads of a run `--there`, run or not: who ran it, on what.
    if let Real::There = how {
        let (mut report, version) = match ran {
            Ok((run, installed)) => (run.report, installed.ok().flatten()),
            Err(not_run) => (not_run, None),
        };
        report["there"] = json!({"host": target::here(), "by": format!("truefit {}", env!("TRUEFIT_VERSION")),
            "digest": before.digest, "version": version});
        return report;
    }
    let (
        Run {
            mut report,
            differing,
            blocked,
        },
        installed,
    ) = match ran {
        Ok(ran) => ran,
        Err(not_run) => return not_run,
    };
    // An input changed while it ran: what it ran is neither the old inputs nor the new.
    if s.inputs(root, settings).map(|i| i.digest).as_ref() != Ok(&before.digest) {
        report["result"] = "fail".into();
        report["fault"] =
            "its inputs changed while it ran, so it records nothing: run it again".into();
        return report;
    }
    let ok = report["result"] == "pass";
    let mut record = json!({"date": crate::date::today(), "version": installed.as_ref().ok(),
        "target": target.map(|(label, _)| label),
        "by": format!("truefit {}", env!("TRUEFIT_VERSION")), "digest": before.digest, "inputs": before.files});
    let results = (report["cases"].as_array().into_iter().flatten()).map(|c| {
        (
            c["case"].as_str().unwrap_or("").to_string(),
            c["result"].clone(),
        )
    });
    record["cases"] = Value::Object(results.collect());
    // The last real run's differing cases, kept until a real run of every
    // case finds none: which parts differ, never what either side printed.
    let differ = differ_file(&s.name);
    let mut written = if differing.is_empty() && !blocked.is_empty() {
        Ok(())
    } else if differing.is_empty() {
        let path = root.join(&differ);
        if path.exists() {
            std::fs::remove_file(path)
        } else {
            Ok(())
        }
    } else {
        let mut cases = record.clone();
        cases["differ"] = parts(&differing);
        write(root, &differ, &cases)
    }
    .map_err(|e| format!("cannot write {differ}: {e}"));
    if ok {
        let file = record_file(&s.name);
        written = written.and_then(|()| {
            write(root, &file, &record).map_err(|e| format!("cannot write {file}: {e}"))
        });
    }
    if let Err(e) = written {
        report["result"] = "fail".into();
        report["fault"] = e.into();
    }
    if ok {
        report["real_run"] = record;
    }
    if let Err(e) = installed {
        report["version"] = e.into();
    }
    report
}

impl Standin {
    /// What its real run reads, bound by digest: its declaration but what
    /// only describes it (`name`, `needs`, `no_faults`), the stand-in's file,
    /// each relative path its command lines name, its cases' `dir`s whole and
    /// what `inputs` names. Err: an `inputs` glob names no file here.
    pub fn inputs(&self, root: &Path, settings: &Settings) -> Result<Inputs, String> {
        let cases: Vec<Value> = (self.case.iter())
            .map(|c| json!({"name": c.name, "args": c.args, "stdin": c.stdin, "env": c.env, "dir": c.dir, "files": c.files, "fault": c.fault, "ready": c.ready}))
            .collect();
        let normalise: Vec<Value> = (self.normalise.iter())
            .map(|n| json!([n.pattern, n.replace]))
            .collect();
        let declared = json!({"run": self.run, "real": self.real, "ready": self.ready,
            "version": self.version, "compare": self.compare, "normalise": normalise,
            "faults": self.faults, "fault_env": self.fault_env, "inputs": self.inputs, "cases": cases});
        let (program, _) = self.programs(root, &settings.globs());
        let readies = self.case.iter().flat_map(|c| &c.ready);
        let words = (self.run.iter().chain(&self.real).chain(&self.ready))
            .chain(&self.version)
            .chain(readies)
            .chain([&program]);
        let mut paths: Vec<String> = words
            .filter(|w| w.contains('/') && !w.starts_with('/') && root.join(w).is_file())
            .map(|w| w.trim_start_matches("./").to_string())
            .collect();
        for dir in self.case.iter().filter_map(|c| c.dir.as_ref()) {
            paths.extend(crate::glob::expand(root, &format!("{dir}/**")));
        }
        for glob in &self.inputs {
            let found = crate::glob::expand(root, glob);
            if found.is_empty() {
                return Err(format!("its input `{glob}` (`inputs`) names no file here"));
            }
            paths.extend(found);
        }
        paths.sort();
        paths.dedup();
        Ok(Inputs::bind(root, &declared, &paths))
    }

    /// Its last passing real run's record, or null: none.
    pub fn record(&self, root: &Path) -> Value {
        read(root, &record_file(&self.name))
    }

    /// Why `record` no longer holds for its inputs `now` (`evidence::stale`);
    /// `installed` is its version command's answer, when it was run.
    pub fn stale(
        &self,
        record: &Value,
        now: &Result<Inputs, String>,
        settings: &Settings,
        installed: Option<&str>,
    ) -> Vec<String> {
        let today = date::days(&date::today()).unwrap_or(0);
        evidence::stale(
            record,
            now,
            self.target.as_deref(),
            installed,
            today,
            settings.fresh_days,
        )
    }

    /// The command that runs its real run again, on its target if it names one.
    pub fn accept(&self) -> String {
        let on = (self.target.as_ref()).map_or(String::new(), |t| format!(" --on {t}"));
        format!("truefit contract --real {}{on}", self.name)
    }

    /// Its `normalise` rules, compiled (`faults` refuses one that is no regex).
    fn rules(&self) -> Vec<(regex_lite::Regex, &str)> {
        (self.normalise.iter())
            .map(|n| {
                (
                    regex_lite::Regex::new(&n.pattern).unwrap(),
                    n.replace.as_str(),
                )
            })
            .collect()
    }

    /// The stand-in itself, as a path or `run[0]`'s word, and the real
    /// program it stands in for. `run` may start with a wrapper: the stand-in
    /// is its word naming a file under `standins` (`[contract] standins`), by
    /// its path or, when one file there has that name, by its name alone (a
    /// wrapper running it from beside itself), a word past the first before
    /// the first (a wrapper kept among the stand-ins); else `run[0]`. The real
    /// program is `real`'s word in the same place when `real` starts with the
    /// same wrapper, else `real[0]`.
    pub fn programs(&self, root: &Path, standins: &[String]) -> (String, &str) {
        let (_, program, real) = self.places(root, standins);
        (program, &self.real[real])
    }

    /// Which word of `run` is the stand-in, the stand-in itself, and which
    /// word of `real` is the real program, as `programs` says.
    fn places(&self, root: &Path, standins: &[String]) -> (usize, String, usize) {
        let canon = |w: &str| find(root, w)?.canonicalize().ok();
        // A file reached through two paths (a declared one and a default) is one.
        let mut seen = std::collections::HashSet::new();
        let under: Vec<String> = standins
            .iter()
            .flat_map(|g| crate::glob::expand(root, g))
            .filter(|u| seen.insert(canon(u).unwrap_or_else(|| u.into())))
            .collect();
        let named = |w: &str| {
            if let Some(c) = canon(w).filter(|_| w.contains('/')) {
                return under
                    .iter()
                    .any(|u| canon(u).as_ref() == Some(&c))
                    .then(|| w.to_string());
            }
            // A stand-in that is gone is still the one `run` names.
            if w.contains('/') {
                return standins
                    .iter()
                    .any(|g| crate::glob::covers(g, w))
                    .then(|| w.to_string());
            }
            let mut by_name = under
                .iter()
                .filter(|u| Path::new(u).file_name().is_some_and(|n| n == w));
            match (by_name.next(), by_name.next()) {
                (Some(u), None) => Some(u.clone()),
                _ => None,
            }
        };
        // A word past the first is behind a wrapper, which may sit among the
        // stand-ins itself; so it is looked for first.
        let words = (self.run.iter().enumerate()).cycle().skip(1);
        let (at, program) = (words.take(self.run.len()))
            .find_map(|(i, w)| Some((i, named(w)?)))
            .unwrap_or((0, self.run[0].clone()));
        let same = at < self.real.len() && self.real[..at] == self.run[..at];
        (at, program, if same { at } else { 0 })
    }
}

/// Where stand-ins are looked for in every repo, beside `[contract]
/// standins`: the place the generators (agent-cli, tide-cli, agent-xcode)
/// put a new one, `tests/standins/`, and the places repos already use, at
/// the root (`Tests/` too, as Swift names it) and in each crate of a
/// workspace.
pub const DEFAULT_STANDINS: [&str; 12] = [
    "tests/standins",
    "tests/fake",
    "tests/fakes",
    "tests/fake-*",
    "Tests/standins",
    "Tests/fake",
    "Tests/fakes",
    "Tests/fake-*",
    "crates/*/tests/standins",
    "crates/*/tests/fake",
    "crates/*/tests/fakes",
    "crates/*/tests/fake-*",
];

/// What the stand-in paths hold, against what `[[standin]]`s declare.
pub struct Survey {
    /// Every path looked under: `[contract] standins`, then the defaults.
    pub looked: Vec<String>,
    /// Each stand-in found there, with the path that found it.
    pub found: Vec<(String, String)>,
    /// Of `found`, those no `[[standin]]`'s `run` names.
    pub unregistered: Vec<(String, String)>,
    /// Each declared path that holds no file: a typo hides what it meant.
    pub empty: Vec<String>,
    /// Each declared stand-in, by name, whose file no path looked under
    /// covers, with that file: its new siblings would go unseen.
    pub outside: Vec<(String, String)>,
}

/// Looks for the repo's stand-ins: under `[contract] standins` and
/// [`DEFAULT_STANDINS`], each program there (executable, a `#!` line, or a
/// script's source by its extension; a data fixture is none), and which of
/// them a `[[standin]]` names in its `run`, wrapper and all.
pub fn survey(root: &Path, config: &Config) -> Survey {
    let looked = config.contract.globs();
    let declared = config.contract.standins.as_deref().unwrap_or_default();
    let canon = |w: &str| root.join(w).canonicalize().ok();
    let bare = |p: &str| p.trim_start_matches("./").to_string();
    let under: Vec<(&String, Vec<String>)> = (looked.iter())
        .map(|g| (g, crate::glob::expand(root, g)))
        .collect();
    // Each file looked at, told apart as the disk tells them: on a
    // case-insensitive one `tests/x` and `Tests/x` are one file.
    let reached: Vec<_> = (under.iter())
        .flat_map(|(_, paths)| paths.iter().filter_map(|p| canon(p)))
        .collect();
    let (mut named, mut outside) = (Vec::new(), Vec::new());
    for s in &config.standin {
        let program = bare(&s.programs(root, &looked).0);
        let covered = (looked.iter()).any(|g| crate::glob::covers(&bare(g), &program))
            || canon(&program).is_some_and(|c| reached.contains(&c));
        if !covered {
            outside.push((s.name.clone(), program.clone()));
        }
        let words = s.run.iter().filter(|w| w.contains('/'));
        named.extend(words.chain([&program]).filter_map(|w| canon(w)));
    }
    let (mut found, mut unregistered, mut empty) = (Vec::new(), Vec::new(), Vec::new());
    for (glob, paths) in under {
        if paths.is_empty() && declared.contains(glob) {
            empty.push(glob.clone());
        }
        for path in paths {
            if program(&root.join(&path)) && !found.iter().any(|(p, _)| *p == path) {
                if !canon(&path).is_some_and(|c| named.contains(&c)) {
                    unregistered.push((path.clone(), glob.clone()));
                }
                found.push((path, glob.clone()));
            }
        }
    }
    Survey {
        looked,
        found,
        unregistered,
        empty,
        outside,
    }
}

/// Whether the file at `path` is a program: executable, opening with a
/// `#!` line, or a script's source a wrapper runs (by its extension).
fn program(path: &Path) -> bool {
    use std::io::Read;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    const SCRIPTS: [&str; 12] = [
        "sh", "bash", "zsh", "py", "rb", "pl", "js", "mjs", "ts", "swift", "rs", "go",
    ];
    #[cfg(windows)]
    let executable = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            ["exe", "com", "cmd", "bat", "ps1"]
                .iter()
                .any(|e| ext.eq_ignore_ascii_case(e))
        });
    #[cfg(unix)]
    let executable = std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o111 != 0);
    let mut head = [0u8; 2];
    let shebang = std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut head))
        .is_ok()
        && &head == b"#!";
    let script = path
        .extension()
        .is_some_and(|e| SCRIPTS.iter().any(|s| e == *s));
    executable || shebang || script
}

/// The tasks the stand-ins in `config` call for (`truefit next`): one found
/// under the stand-in paths without a contract, a stale contract, no fault
/// declared, a case answering unlike the real program; with notes on what
/// could not be looked at.
pub fn tasks(root: &Path, config: &Config) -> (Vec<Value>, Vec<String>) {
    let globs = &config.contract.globs();
    let mut notes = Vec::new();
    if config.contract.standins.is_none() {
        notes.push(format!(
            "no `[contract] standins` in {CONFIG}: stand-ins are looked for only in the default places ({}); list where else the repo's stand-ins live",
            DEFAULT_STANDINS.join(", ")
        ));
    }
    let mut tasks: Vec<Value> = (survey(root, config).unregistered.iter())
        .map(|(path, glob)| no_contract(path, glob))
        .collect();
    for s in &config.standin {
        let (program, real) = s.programs(root, globs);
        // A contract verified on another machine is neither run nor read here.
        let elsewhere =
            (s.target.as_deref()).filter(|t| !target::find(root, t).is_ok_and(|t| t.is_here()));
        let installed = if elsewhere.is_none() {
            version(root, s, config.contract.fact_limit)
        } else {
            Ok(None)
        }
        .unwrap_or_else(|e| {
            notes.push(format!(
                "stand-in {}: {e}; its installed version is not compared",
                s.name
            ));
            None
        });
        let fresh_days = config.contract.fresh_days;
        let record = read(root, &record_file(&s.name));
        let now = s.inputs(root, &config.contract);
        let mut why = s.stale(&record, &now, &config.contract, installed.as_deref());
        // The last real run's differing cases, unless a real run here is newer.
        let mut differ = read(root, &differ_file(&s.name));
        if let Some(t) = elsewhere.filter(|_| !why.is_empty()) {
            why.push(format!(
                "only its target `{t}` runs it, and this host is not it"
            ));
        } else if !why.is_empty() {
            let limit = config.contract.real_limit;
            let start = Instant::now();
            let deadline = (start + Duration::from_secs(limit), limit);
            match real_run(root, s, &config.contract, Some(deadline)) {
                Ok(run) if run.report["result"] == "pass" => {
                    notes.push(format!(
                        "stand-in {} is stale ({}), but its real run here, by next, found every case agrees: {} cases, version {}, {} s; a stale-contract task waits for a real run that cannot run or differs",
                        s.name,
                        why.join("; "),
                        s.case.len(),
                        installed.as_deref().unwrap_or("unknown"),
                        start.elapsed().as_secs()
                    ));
                    why.clear();
                    differ = Value::Null;
                }
                Ok(run) if !run.differing.is_empty() => {
                    why.clear();
                    differ = json!({"date": date::today(), "version": installed, "differ": parts(&run.differing), "answers": run.differing});
                }
                Ok(run) => why.push(format!(
                    "its real run here could not run every case: {}",
                    run.blocked.join("; ")
                )),
                Err(report) => why.push(format!(
                    "its real run here is not run: {}",
                    report["why"].as_str().unwrap_or("")
                )),
            }
        }
        if !why.is_empty() {
            tasks.push(stale_task(s, real, record, installed, fresh_days, why));
        }
        tasks.extend(standin_without_faults(root, s, (&program, real)));
        if !differ.is_null() {
            tasks.push(differing(s, (&program, real), differ));
        }
    }
    (tasks, notes)
}

fn no_contract(path: &str, glob: &str) -> Value {
    let name = Path::new(path)
        .file_name()
        .map_or(path.into(), |n| n.to_string_lossy());
    json!({
        "kind": "no-contract",
        "summary": format!("stand-in {path} has no contract"),
        "files": [path, CONFIG],
        "evidence": {"standin": path, "found_by": glob},
        "steps": format!("Read the system's code where it runs the real program `{path}` stands in for (not the stand-in), and declare a [[standin]] in {cfg} with run = [\"{path}\"] and that program as `real`: a case for each command line the system runs and each answer it tells apart (`truefit --help`, what a contract covers). Run `truefit contract` until every case runs, then the accept command where the real program runs; when its cases differ, make the stand-in answer as the real program does. Commit {cfg} and .truefit/.", cfg = CONFIG),
        "accept": format!("truefit contract --real {name}"),
    })
}

/// The `stale-contract` task of `s`, stale for `why`.
fn stale_task(
    s: &Standin,
    real: &str,
    record: Value,
    installed: Option<String>,
    fresh_days: u64,
    why: Vec<String>,
) -> Value {
    let file = record_file(&s.name);
    json!({
        "kind": "stale-contract",
        "summary": format!("stand-in {}: {}", s.name, why.join("; ")),
        "files": [file],
        "evidence": {"standin": s.name, "real_run": record, "installed": installed, "fresh_days": fresh_days, "why": why},
        "steps": format!("Run the accept command where `{0}` runs. When every case agrees, commit {file}: the contract is fresh. When a case differs, make the stand-in answer as `{0}` does (the differing case's answers are printed), never the case or a normalise rule to hide what the system reads, and run it again. When it is not run, give it what it `needs` here.", real),
        "accept": s.accept(),
    })
}

/// A `standin-without-faults` task, if `s` declares no fault and no
/// `no_faults` kept for the stand-in as it is now.
fn standin_without_faults(
    root: &Path,
    s: &Standin,
    (program, real): (&str, &str),
) -> Option<Value> {
    let (why, sha) = without_faults(root, s, program)?;
    let kept = s.no_faults.as_ref();
    Some(json!({
        "kind": "standin-without-faults",
        "summary": format!("stand-in {}: {why}", s.name),
        "files": [program, CONFIG],
        "evidence": {"standin": s.name, "run": program, "sha256": sha, "no_faults": kept.map(|k| json!({"why": k.why, "sha256": k.sha256})), "why": why},
        "steps": format!("Read the system's code at each call to `{real}` (not the stand-in). For each call whose error the system handles, or drops, after an earlier step took effect (a token issued, a file written, a message sent), name that failure as a fault: add it to the [[standin]]'s `faults` in {cfg}, make the stand-in answer it when its `fault_env` (default TRUEFIT_FAULT) names it, and declare a [[standin.case]] with `fault` set whose real side fails as `{real}` does (an edit it refuses, an unreachable network; one it cannot be made to fail here gets `ready` and `needs`). Then write the system's test that runs that fault through the stand-in and checks what the system does after it. If no call can fail usefully, set no_faults = {{ why = \"<why>\", sha256 = \"<the evidence's sha256>\" }} on the [[standin]]: it is not asked again until the stand-in changes. Commit {cfg}, the stand-in and the test.", cfg = CONFIG),
        "accept": s.accept(),
    }))
}

fn differing(s: &Standin, (program, real): (&str, &str), run: Value) -> Value {
    let file = differ_file(&s.name);
    // By `differ`, or an older truefit's `cases`, each with its answers.
    let old = (run["cases"].as_array().into_iter().flatten()).filter_map(|c| c["case"].as_str());
    let cases: Vec<&str> = (run["differ"].as_object().into_iter().flatten())
        .map(|(c, _)| c.as_str())
        .chain(old)
        .collect();
    json!({
        "kind": "differing-case",
        "summary": format!("stand-in {} answers unlike `{}` in {}", s.name, real, cases.join(", ")),
        "files": [program, file],
        "evidence": {"standin": s.name, "real_run": run},
        "steps": format!("For each case in the evidence, read which parts `differ` and both answers (`standin`, `real`, in `answers` when next ran it here; the committed record keeps none of what either side printed, so run the accept command to see them). Fix the stand-in `{}` so it answers as `{}` does: the real program is right. Do not change the case, and add a normalise rule only for what differs from run to run (dates, paths, ids), never for what the system reads. Run the accept command; when every case agrees it removes {file}: commit .truefit/. A difference from `{}` that no case shows (one you read in its code, its docs or a run) is written as a case, so the real run records it as differing until the stand-in or the system changes; never only in a comment.", program, real, real),
        "accept": s.accept(),
    })
}
/// Why every test through `s` can only succeed, with its stand-in's
/// (`program`'s) SHA-256 now; None when it declares faults, or `no_faults`
/// for it as it is now.
pub fn without_faults(
    root: &Path,
    s: &Standin,
    program: &str,
) -> Option<(&'static str, Option<String>)> {
    let sha = find(root, program).and_then(|p| crate::host::sha256(&p));
    let kept = s.no_faults.as_ref();
    if !s.faults.is_empty() || kept.is_some_and(|k| Some(&k.sha256) == sha.as_ref()) {
        return None;
    }
    let why = if kept.is_some() {
        "the stand-in changed since it was marked as answering no fault"
    } else {
        "it declares no fault: every test through it can only succeed"
    };
    Some((why, sha))
}

/// Where a stand-in's last passing real run is kept: its date and version.
fn record_file(name: &str) -> String {
    format!(".truefit/{name}.json")
}

/// Where the last real run's differing cases are kept, while there are any.
fn differ_file(name: &str) -> String {
    format!(".truefit/{name}.differ.json")
}

/// The first line its `version` command prints here, or None: none declared,
/// or it cannot run; Err when it ran past `limit` seconds.
fn version(root: &Path, s: &Standin, limit: u64) -> Result<Option<String>, String> {
    Ok(quiet(root, &s.version, limit)?.map(|out| {
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .to_string()
    }))
}

fn differ(compare: &[String], a: &Answer, b: &Answer) -> Vec<String> {
    compare
        .iter()
        .filter(|p| match p.as_str() {
            "exit" => a.exit != b.exit,
            "stdout" => a.stdout != b.stdout,
            "stderr" => a.stderr != b.stderr,
            _ => a.files != b.files,
        })
        .cloned()
        .collect()
}

/// Whether `argv` is empty or succeeds here within `limit` seconds: a real
/// run (or one case of it) may go ahead; else why not.
fn ready(root: &Path, argv: &[String], limit: u64) -> Result<(), String> {
    match quiet(root, argv, limit)? {
        _ if argv.is_empty() => Ok(()),
        Some(out) if out.status.success() => Ok(()),
        _ => Err(format!("`{}` did not succeed", argv.join(" "))),
    }
}

/// Runs `prefix` + the case's args in a fresh directory holding a copy of the
/// case's `dir`, and answers what it said, normalised. A wrapper is
/// given its program's path absolute, so it holds there; the answer has it as
/// declared. A wrapper's answer does not tell whether the stand-in started, so
/// one that cannot be started is an Err before the wrapper runs.
fn answer(
    root: &Path,
    // The command line, and which word is its program: past 0, behind a wrapper.
    (prefix, at): (&[String], usize),
    // The stand-in, and the variable that tells it a case's fault; None on the real side.
    standin: Option<(&str, &str)>,
    c: &Case,
    rules: &[(regex_lite::Regex, &str)],
    // When it is killed, if ever.
    deadline: Option<Instant>,
) -> Result<Answer, String> {
    let mut words = prefix.to_vec();
    let program = find(root, &words[0]).ok_or_else(|| format!("`{}` is not found", words[0]))?;
    let declared = &prefix[at];
    if at > 0 && declared.contains('/') {
        words[at] = root.join(declared).to_string_lossy().into_owned();
    }
    let given = &words[at];
    let work = scratch()?;
    if let Some(dir) = &c.dir {
        copy(&root.join(dir), &work).map_err(|e| format!("cannot copy case dir `{dir}`: {e}"))?;
    }
    if let Some((standin, _)) = standin.filter(|_| at > 0) {
        let path = c.env.get("PATH").map(Into::into);
        startable(
            &root.join(standin),
            &work,
            path.or(std::env::var_os("PATH")),
        )
        .map_err(|why| format!("stand-in `{standin}` cannot be started: {why}"))?;
    }
    let fault_env = standin.map(|(_, env)| env);
    let mut command = crate::host::program_command(&program);
    command
        .args(&words[1..])
        .args(&c.args)
        .envs(&c.env)
        .envs(fault_env.zip(c.fault.as_deref()))
        .current_dir(&*work);
    let left = deadline.map(|d| d.saturating_duration_since(Instant::now()));
    let out = bounded(command, c.stdin.clone().into_bytes(), left)
        .map_err(|TimedOut| format!("`{}` was killed at its limit", program.display()))?
        .map_err(|e| format!("cannot run `{}`: {e}", program.display()))?;
    let norm = |b: &[u8]| {
        let said = String::from_utf8_lossy(b).replace(given, declared);
        normalise(&said, &work, rules)
    };
    let files = c
        .files
        .iter()
        .map(|f| {
            (
                f.clone(),
                std::fs::read(work.join(f)).ok().map(|b| norm(&b)),
            )
        })
        .collect();
    Ok(Answer {
        exit: out.status.code(),
        stdout: norm(&out.stdout),
        stderr: norm(&out.stderr),
        files,
    })
}

fn normalise(text: &str, work: &Path, rules: &[(regex_lite::Regex, &str)]) -> String {
    let mut t = text.to_string();
    for w in [work.to_path_buf(), work.canonicalize().unwrap_or_default()] {
        if !w.as_os_str().is_empty() {
            t = t.replace(&*w.to_string_lossy(), "<dir>");
        }
    }
    for (re, with) in rules {
        t = re.replace_all(&t, *with).into_owned();
    }
    t
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            std::fs::create_dir_all(&target)?;
            copy(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalise_replaces_the_case_dir_then_the_rules() {
        let rules = [(
            regex_lite::Regex::new(r"\d{4}-\d\d-\d\d").unwrap(),
            "<date>",
        )];
        let work = Path::new("/no/such/work");
        assert_eq!(
            normalise("/no/such/work/a on 2026-11-21", work, &rules),
            "<dir>/a on <date>"
        );
    }

    #[test]
    fn differ_names_each_compared_part_that_differs() {
        let a = Answer {
            exit: Some(0),
            stdout: "x".into(),
            stderr: "e".into(),
            files: BTreeMap::new(),
        };
        let mut b = Answer {
            exit: Some(1),
            stdout: "x".into(),
            stderr: "f".into(),
            files: BTreeMap::new(),
        };
        let all: Vec<String> = PARTS.iter().map(|p| p.to_string()).collect();
        assert_eq!(differ(&all, &a, &b), ["exit", "stderr"]);
        assert!(differ(&["stdout".into()], &a, &b).is_empty());
        b.files.insert("f".into(), None);
        assert_eq!(differ(&["files".into()], &a, &b), ["files"]);
    }
}
