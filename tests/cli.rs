use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A fresh directory of one test's own under `$TMPDIR`, removed with all in
/// it as this drops: a test leaves nothing in the shared temporary directory.
struct Tmp(PathBuf);

impl std::ops::Deref for Tmp {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for Tmp {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `truefit-test-<pid>-<name>`, made fresh.
fn tmp(name: &str) -> Tmp {
    let dir = std::env::temp_dir().join(format!("truefit-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Tmp(dir)
}

fn truefit_in(dir: &Path, args: &[&str]) -> (Option<i32>, Value) {
    answer(
        Command::new(env!("CARGO_BIN_EXE_truefit"))
            .args(args)
            .current_dir(dir),
    )
}

/// The exit code and stdout's JSON object (null if none) of `command`'s run.
fn answer(command: &mut Command) -> (Option<i32>, Value) {
    let out = command.output().unwrap();
    let json = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
    (out.status.code(), json)
}

/// Flags for the JVM of each TLC run in a test (JAVA_TOOL_OPTIONS), which
/// change its cost and never its answers. C1 only: a sample's run is over
/// before C2's compiles pay off (half the CPU of each TLC run here). And
/// TLC's classes from a CDS archive of the pinned jar, made once for each
/// `java` and shared by every test process (each test is one), rather than
/// loaded and verified anew by each run (a fifth of the CPU of each `truefit
/// model` here); without the jar or the archive, C1 only.
fn tlc_jvm() -> &'static str {
    static FLAGS: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FLAGS.get_or_init(|| {
        let c1 = "-XX:TieredStopAtLevel=1";
        let jar = PathBuf::from(std::env::var("HOME").unwrap())
            .join(".local/share/truefit/tlc/1.7.4/tla2tools.jar");
        // Its name is the `java` and jar it is for: another's it cannot map.
        let Ok(version) = Command::new("java").arg("-version").output() else {
            return c1.to_string();
        };
        let mut h = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(&(&version.stderr, &jar), &mut h);
        let id = std::hash::Hasher::finish(&h);
        let archive = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("tlc-{id:x}.jsa"));
        let flags = format!("{c1} -XX:SharedArchiveFile={}", archive.display());
        if archive.is_file() {
            return flags;
        }
        let dir = model_sample("cds", &[]);
        // Installs the pinned TLC if it is not yet, and runs none.
        truefit_in(&dir, &["model", "--trace", "none.jsonl"]);
        // Written aside, then renamed: a process reading it sees all or none.
        let part = archive.with_extension(format!("{}.part", std::process::id()));
        let _ = std::fs::create_dir_all(env!("CARGO_TARGET_TMPDIR"));
        let made = Command::new("java")
            .arg(c1)
            .arg(format!("-XX:ArchiveClassesAtExit={}", part.display()))
            .arg(format!("-Djava.io.tmpdir={}", dir.display()))
            .arg("-cp")
            .arg(&jar)
            .args([
                "tlc2.TLC",
                "-workers",
                "1",
                "-config",
                "Queue.cfg",
                "Queue.tla",
            ])
            .current_dir(&dir)
            .output()
            .is_ok_and(|o| o.status.success());
        if made && std::fs::rename(&part, &archive).is_ok() {
            flags
        } else {
            c1.to_string()
        }
    })
}

/// `truefit_in`, with each TLC run's JVM given `tlc_jvm()`.
fn truefit_c1_in(dir: &Path, args: &[&str]) -> (Option<i32>, Value) {
    answer(
        Command::new(env!("CARGO_BIN_EXE_truefit"))
            .args(args)
            .current_dir(dir)
            .env("JAVA_TOOL_OPTIONS", tlc_jvm()),
    )
}

fn truefit(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_truefit"))
        .args(args)
        .output()
        .unwrap()
}

/// A copy of `testdata/<name>` in a fresh directory, so a real run's record
/// lands there and not in the repo.
fn sample(name: &str, tag: &str) -> Tmp {
    let dir = tmp(tag);
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testdata")
        .join(name);
    let ok = Command::new("cp")
        .arg("-R")
        .arg(format!("{}/.", from.display()))
        .arg(&*dir)
        .status()
        .unwrap();
    assert!(ok.success());
    // What runs left there, but the committed traces.
    for e in std::fs::read_dir(dir.join(".truefit"))
        .into_iter()
        .flatten()
    {
        let e = e.unwrap();
        if e.file_name() != "traces" {
            let _ = std::fs::remove_dir_all(e.path());
            let _ = std::fs::remove_file(e.path());
        }
    }
    dir
}

fn config(name: &str, toml: &str) -> Tmp {
    let dir = tmp(name);
    std::fs::write(dir.join("truefit.toml"), toml).unwrap();
    dir
}

#[test]
fn help_is_the_manual() {
    let out = truefit(&["--help"]);
    assert!(out.status.success());
    // The whole of src/manual.md, as it is: no other copy to drift from.
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        include_str!("../src/manual.md")
    );
}

#[test]
fn each_commands_help_is_its_section_and_an_unknown_command_exits_2_naming_the_manual() {
    let manual = include_str!("../src/manual.md");
    for command in ["contract", "sim", "model", "promise", "next"] {
        for flag in ["--help", "-h"] {
            let out = truefit(&[command, flag]);
            assert_eq!(out.status.code(), Some(0), "{command} {flag}");
            let help = String::from_utf8(out.stdout).unwrap();
            assert!(
                help.starts_with(&format!("## `truefit {command}")),
                "{help}"
            );
            // Whole, and no other section's: the next one starts where it ends.
            assert!(!help.contains("\n## "), "{command} {flag}");
            let (_, after) = manual.split_once(&help).unwrap();
            assert!(after.is_empty() || after.starts_with("## "), "{command}");
        }
    }
    for unknown in [&["frob"][..], &["frob", "--help"]] {
        let out = truefit(unknown);
        assert_eq!(out.status.code(), Some(2), "{unknown:?}");
        let said = String::from_utf8(out.stderr).unwrap();
        assert!(said.contains("truefit --help"), "{unknown:?}: {said}");
    }
}

/// The manual names every decision of docs/adr/ by its file, so an agent
/// learns what truefit decided from the help, not by listing the repo.
#[test]
fn the_manual_names_each_decision() {
    let manual = include_str!("../src/manual.md");
    let adrs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/adr");
    for entry in std::fs::read_dir(adrs).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        assert!(manual.contains(&name), "the manual does not name {name}");
    }
}

/// On one copy of the plutil sample: its stand-ins run every case; the true
/// one agrees with plutil and its real run is recorded; the wrong one differs
/// and both answers are printed.
#[test]
fn the_sample_stand_ins_run_every_case_the_true_one_agrees_and_the_wrong_one_differs() {
    let dir = sample("plutil", "real");
    let (code, out) = truefit_in(&dir, &["contract"]);
    assert_eq!(code, Some(0), "every case runs: {out:#}");
    assert_eq!(out["standins"][0]["cases"].as_array().unwrap().len(), 5);
    assert_eq!(out["standins"][1]["result"], "pass");
    assert!(out["next"].as_str().unwrap().contains("--real"));

    let (code, out) = truefit_in(&dir, &["contract", "--real", "plutil"]);
    assert_eq!(code, Some(0), "{out:#}");
    let s = &out["standins"][0];
    assert!(
        s["cases"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["result"] == "agree")
    );
    let record: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join(".truefit/plutil.json")).unwrap())
            .unwrap();
    assert_eq!(record, s["real_run"]);
    let utc = Command::new("date")
        .args(["-u", "+%F"])
        .output()
        .unwrap()
        .stdout;
    assert_eq!(record["date"], String::from_utf8(utc).unwrap().trim());
    let version = Command::new("sw_vers")
        .arg("-productVersion")
        .output()
        .unwrap()
        .stdout;
    assert_eq!(
        record["version"],
        String::from_utf8(version).unwrap().trim(),
        "the recorded version is its `version` command's first line"
    );
    let (_, plain) = truefit_in(&dir, &["contract"]);
    assert_eq!(plain["standins"][0]["real_run"], record);

    let (code, out) = truefit_in(&dir, &["contract", "--real", "plutil-wrong"]);
    assert_eq!(code, Some(1), "the wrong stand-in differs: {out:#}");
    let lint = &out["standins"][0]["cases"][0];
    assert_eq!(lint["result"], "differ");
    assert_eq!(
        lint["differ"],
        serde_json::json!(["exit", "stdout", "stderr"])
    );
    assert_eq!(lint["standin"]["stdout"], "bad.plist: OK\n");
    assert_eq!(lint["real"]["stderr"], "bad.plist: (<why>)\n");
    assert_eq!(lint["real"]["exit"], 1);
    assert!(!dir.join(".truefit/plutil-wrong.json").exists());
    assert!(
        out["next"]
            .as_str()
            .unwrap()
            .contains("answer as `plutil` does")
    );
}

#[test]
fn a_real_program_missing_from_path_is_not_run() {
    let (code, out) = truefit_in(&sample("missing", "missing"), &["contract", "--real"]);
    assert_eq!(code, Some(1), "{out:#}");
    let s = &out["standins"][0];
    assert_eq!(s["result"], "not run");
    assert_eq!(s["needs"], "truefit-no-such-program 1.x on PATH, logged in");
    assert!(s.get("cases").is_none());
    assert!(
        out["next"]
            .as_str()
            .unwrap()
            .starts_with("give `truefit-no-such-program` what it needs")
    );
}

#[test]
fn a_real_program_not_ready_is_not_run_and_needs_defaults_to_path() {
    let dir = config(
        "unready",
        r#"[[standin]]
name = "t"
run = ["/bin/echo"]
real = ["echo"]
ready = ["false"]
[[standin.case]]
name = "c"
"#,
    );
    let (code, out) = truefit_in(&dir, &["contract", "--real", "t"]);
    assert_eq!(code, Some(1), "{out:#}");
    assert_eq!(out["standins"][0]["result"], "not run");
    assert_eq!(out["standins"][0]["needs"], "`echo` on PATH");
}

#[test]
fn a_stand_in_that_cannot_run_its_case_fails() {
    let dir = config(
        "cannot",
        r#"[[standin]]
name = "t"
run = ["./no-such-stand-in"]
real = ["echo"]
[[standin.case]]
name = "c"
"#,
    );
    let (code, out) = truefit_in(&dir, &["contract"]);
    assert_eq!(code, Some(1), "{out:#}");
    assert_eq!(out["standins"][0]["cases"][0]["result"], "cannot run");
    assert!(
        out["next"]
            .as_str()
            .unwrap()
            .contains("run each of its cases")
    );
    let (code, out) = truefit_in(&dir, &["contract", "--real"]);
    assert_eq!(code, Some(1), "{out:#}");
    assert_eq!(out["standins"][0]["cases"][0]["result"], "cannot run");
}

#[test]
fn a_bad_declaration_is_every_fault_with_its_fix_and_exit_2() {
    let dir = config(
        "bad",
        r#"[[standin]]
name = "t"
run = []
real = ["echo"]
compare = ["colour"]
normalise = [{ pattern = "(", replace = "" }]
[[standin]]
name = "t"
run = ["x"]
real = ["y"]
faults = ["gone"]
no_faults = { why = "x", sha256 = "y" }
[[standin.case]]
name = "c"
fault = "other"
"#,
    );
    let (code, out) = truefit_in(&dir, &["contract"]);
    assert_eq!(code, Some(2), "{out:#}");
    let faults = out["error"].as_array().unwrap();
    assert_eq!(faults.len(), 8, "{out:#}");
    for f in [
        "stand-in `t` declares fault `gone` that no case holds",
        "stand-in `t`: case `c` holds fault `other`, not in its `faults`",
        "stand-in `t` declares faults and no_faults",
    ] {
        assert!(faults.iter().any(|g| g["fault"] == f), "{f}: {out:#}");
    }
    assert!(faults.iter().all(|f| f["fix"].is_string()));
}

/// With no stand-in declared the step passes, so a gate keeps it for the
/// first one, and says it checked nothing; without `[contract] standins`, also
/// that `check` looks only in its default places.
#[test]
fn no_stand_in_declared_passes_and_says_it_checked_nothing() {
    for (name, toml, unlisted) in [
        ("none", "", true),
        (
            "none-listed",
            "[contract]\nstandins = [\"tests/fake-*\"]\n",
            false,
        ),
    ] {
        let (code, out) = truefit_in(&config(name, toml), &["contract"]);
        assert_eq!(code, Some(0), "{out:#}");
        assert_eq!(out["checked"], 0);
        assert_eq!(out["standins"], serde_json::json!([]));
        let next = out["next"].as_str().unwrap();
        assert!(next.starts_with("no stand-in is declared"), "{next}");
        assert!(next.contains("checks nothing"), "{next}");
        assert_eq!(next.contains("default places"), unlisted, "{next}");
    }
    let (code, out) = truefit_in(&sample("plutil", "checked"), &["contract"]);
    assert_eq!(code, Some(0), "{out:#}");
    assert_eq!(out["checked"], 2);
    assert_eq!(
        out["next"],
        "nothing; `truefit contract --real` where the real programs run"
    );
}

#[test]
fn faults_exit_2() {
    for (dir, args) in [
        (config("unknown", "foo = 1\n"), vec!["contract"]),
        (config("empty", ""), vec!["contract", "--real", "nobody"]),
        (config("args", ""), vec!["contract", "--frob"]),
        (config("next-args", ""), vec!["next", "--frob"]),
        (config("check-args", ""), vec!["check", "--frob"]),
        (
            config("next-unknown", "[contract]\nfresh = 1\n"),
            vec!["next"],
        ),
        (tmp("no-such-dir-\u{2603}"), vec!["contract"]),
    ] {
        std::fs::create_dir_all(&dir).unwrap();
        let (code, out) = truefit_in(&dir, &args);
        assert_eq!(code, Some(2), "{args:?}: {out:#}");
        assert!(out["error"][0]["fix"].is_string());
    }
}

#[test]
fn a_case_dir_is_copied_whole_and_one_missing_cannot_run() {
    let dir = config(
        "dirs",
        r#"[[standin]]
name = "cat"
run = ["/bin/cat"]
real = ["cat"]
compare = ["stdout", "files"]
[[standin.case]]
name = "nested"
dir = "fixture"
args = ["sub/x.txt"]
files = ["sub/x.txt", "absent"]
[[standin.case]]
name = "no-dir"
dir = "no-such-fixture"
[[standin]]
name = "not-executable"
run = ["fixture/sub/x.txt"]
real = ["cat"]
[[standin.case]]
name = "c"
"#,
    );
    std::fs::create_dir_all(dir.join("fixture/sub")).unwrap();
    std::fs::write(dir.join("fixture/sub/x.txt"), "hi\n").unwrap();
    let (code, out) = truefit_in(&dir, &["contract", "--real", "cat"]);
    assert_eq!(code, Some(1), "{out:#}");
    let cases = &out["standins"][0]["cases"];
    assert_eq!(cases[0]["result"], "agree");
    assert_eq!(cases[1]["result"], "cannot run");
    assert!(
        cases[1]["standin"]
            .as_str()
            .unwrap()
            .contains("no-such-fixture")
    );
    let (_, out) = truefit_in(&dir, &["contract"]);
    let fault = out["standins"][1]["cases"][0]["fault"].as_str().unwrap();
    assert!(fault.starts_with("cannot run"), "{out:#}");
}

#[test]
fn a_real_run_whose_record_cannot_be_written_fails() {
    let dir = config(
        "unwritable",
        "[[standin]]\nname = \"e\"\nrun = [\"/bin/echo\"]\nreal = [\"echo\"]\n[[standin.case]]\nname = \"c\"\nargs = [\"hi\"]\n\
         [[standin]]\nname = \"d\"\nrun = [\"/bin/echo\", \"x\"]\nreal = [\"echo\"]\n[[standin.case]]\nname = \"c\"\n",
    );
    std::fs::write(dir.join(".truefit"), "a file, not a directory").unwrap();
    let (code, out) = truefit_in(&dir, &["contract", "--real"]);
    assert_eq!(code, Some(1), "{out:#}");
    for (i, file) in [".truefit/e.json", ".truefit/d.differ.json"]
        .iter()
        .enumerate()
    {
        assert_eq!(out["standins"][i]["result"], "fail");
        let fault = out["standins"][i]["fault"].as_str().unwrap();
        assert!(fault.contains(file), "{out:#}");
    }
    // `d` declares no `compare`: by default a contract compares exit and stdout.
    assert_eq!(
        out["standins"][1]["cases"][0]["differ"],
        serde_json::json!(["stdout"]),
        "by default a contract compares exit and stdout: {out:#}"
    );
}

#[test]
fn next_gives_each_kind_of_task_once_on_the_sample_with_its_evidence() {
    let dir = sample("plutil", "next");
    let (code, _) = truefit_in(&dir, &["contract", "--real"]);
    assert_eq!(code, Some(1), "plutil-wrong differs");
    // plutil-wrong has no passing real run: next runs it, and it differs.
    std::fs::remove_file(dir.join(".truefit/plutil-wrong.differ.json")).unwrap();
    let (code, out) = truefit_in(&dir, &["next", "--all"]);
    assert_eq!(code, Some(0), "{out:#}");
    assert!(out["by"].as_str().unwrap().starts_with("truefit "));
    assert_eq!(
        out["counts"],
        serde_json::json!({"no-contract": 1, "standin-without-faults": 1, "differing-case": 1})
    );
    let tasks = out["tasks"].as_array().unwrap();
    let kind = |k: &str| tasks.iter().find(|t| t["kind"] == k).unwrap();
    let none = kind("no-contract");
    assert_eq!(none["evidence"]["standin"], "plutil-undeclared");
    assert_eq!(
        none["files"],
        serde_json::json!(["plutil-undeclared", "truefit.toml"])
    );
    assert_eq!(none["accept"], "truefit contract --real plutil-undeclared");
    let differ = kind("differing-case");
    assert_eq!(
        differ["files"],
        serde_json::json!(["./plutil-wrong", ".truefit/plutil-wrong.differ.json"])
    );
    let lint = &differ["evidence"]["real_run"]["answers"][0];
    assert_eq!(lint["case"], "lint-bad");
    assert_eq!(lint["real"]["exit"], 1);
    assert_ne!(lint["standin"], lint["real"]);
    // next writes nothing in the repo: the worker commits a record when a task asks.
    assert!(!dir.join(".truefit/plutil-wrong.differ.json").exists());
    assert_eq!(differ["accept"], "truefit contract --real plutil-wrong");
    for t in tasks {
        assert!(t["steps"].is_string() && t["summary"].is_string(), "{t:#}");
    }
    let (_, first) = truefit_in(&dir, &["next"]);
    assert_eq!(first["task"], tasks[0]);
    assert!(first.get("tasks").is_none());

    // A passing run long ago, against another version: stale for both
    // reasons; it agrees here, so no task, a note.
    std::fs::write(
        dir.join(".truefit/plutil.json"),
        r#"{"date": "2000-01-01", "version": "0.0-other"}"#,
    )
    .unwrap();
    let (_, out) = truefit_in(&dir, &["next", "--all"]);
    assert_eq!(out["counts"].get("stale-contract"), None, "{out:#}");
    let note = (out["notes"].as_array().unwrap().iter())
        .filter_map(|n| n.as_str())
        .find(|n| n.starts_with("stand-in plutil is stale"))
        .unwrap_or_else(|| panic!("{out:#}"));
    assert!(
        note.contains("over fresh_days (30)") && note.contains("0.0-other"),
        "{note}"
    );
    assert!(note.contains("every case agrees: 5 cases"), "{note}");
    assert!(!note.contains("version unknown"), "{note}");
    assert!(
        std::fs::read_to_string(dir.join(".truefit/plutil.json"))
            .unwrap()
            .contains("0.0-other"),
        "next rewrote the record"
    );
}

#[test]
fn a_stand_in_without_faults_is_asked_for_them_until_marked_and_again_once_it_changes() {
    let dir = sample("plutil", "faults");
    let without = |dir: &Path| {
        let (_, out) = truefit_in(dir, &["next", "--all"]);
        out["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["kind"] == "standin-without-faults")
            .cloned()
            .collect::<Vec<_>>()
    };
    let tasks = without(&dir);
    assert_eq!(tasks.len(), 1, "plutil declares its fault: {tasks:#?}");
    let task = &tasks[0];
    assert_eq!(task["evidence"]["standin"], "plutil-wrong");
    assert_eq!(
        task["files"],
        serde_json::json!(["./plutil-wrong", "truefit.toml"])
    );
    assert_eq!(task["accept"], "truefit contract --real plutil-wrong");
    assert!(task["evidence"]["no_faults"].is_null());
    let sha = task["evidence"]["sha256"].as_str().unwrap().to_string();
    assert_eq!(sha.len(), 64);
    let toml = std::fs::read_to_string(dir.join("truefit.toml")).unwrap();
    let marked = toml.replace(
        "run = [\"./plutil-wrong\"]\n",
        &format!("run = [\"./plutil-wrong\"]\nno_faults = {{ why = \"its system never fails\", sha256 = \"{sha}\" }}\n"),
    );
    std::fs::write(dir.join("truefit.toml"), marked).unwrap();
    assert_eq!(without(&dir), Vec::<Value>::new());
    std::fs::write(dir.join("plutil-wrong"), "#!/bin/sh\necho changed\n").unwrap();
    let tasks = without(&dir);
    assert_eq!(tasks.len(), 1);
    assert!(
        tasks[0]["summary"]
            .as_str()
            .unwrap()
            .contains("changed since")
    );
    assert_eq!(
        tasks[0]["evidence"]["no_faults"]["why"],
        "its system never fails"
    );
}

#[test]
fn a_fault_case_the_real_program_cannot_produce_here_is_not_run_with_what_it_needs() {
    let dir = config(
        "unreachable",
        r#"[[standin]]
name = "t"
run = ["/bin/sh", "-c", "[ \"$TRUEFIT_FAULT\" = gone ] && exit 7; echo \"$@\"", "sh"]
real = ["echo"]
faults = ["gone"]
[[standin.case]]
name = "ok"
args = ["hi"]
[[standin.case]]
name = "unreachable"
fault = "gone"
ready = ["false"]
needs = "a network that drops"
[[standin.case]]
name = "unready"
fault = "gone"
ready = ["false"]
"#,
    );
    let (code, out) = truefit_in(&dir, &["contract", "--real"]);
    assert_eq!(code, Some(1), "{out:#}");
    let s = &out["standins"][0];
    assert_eq!(s["result"], "not run");
    assert_eq!(s["needs"], "a network that drops; `false` did not succeed");
    assert_eq!(s["cases"][0]["result"], "agree");
    assert_eq!(s["cases"][1]["result"], "not run");
    assert!(!dir.join(".truefit/t.json").exists());
    // Told its fault, the stand-in exits 7; the real side, never told, would not.
    let toml = std::fs::read_to_string(dir.join("truefit.toml")).unwrap();
    std::fs::write(
        dir.join("truefit.toml"),
        toml.replace("ready = [\"false\"]\nneeds", "needs"),
    )
    .unwrap();
    let (_, out) = truefit_in(&dir, &["contract", "--real"]);
    let case = &out["standins"][0]["cases"][1];
    assert_eq!(
        case["differ"],
        serde_json::json!(["exit", "stdout"]),
        "{out:#}"
    );
    assert_eq!(case["standin"]["exit"], 7);
    assert_eq!(case["real"]["exit"], 0);
}

#[test]
fn next_gives_nothing_once_every_tie_is_fresh() {
    let dir = config(
        "fresh",
        r#"[contract]
standins = ["fakes", "./f*/ech?", "no-such-dir/*"]
[[standin]]
name = "echo"
run = ["fakes/echo"]
real = ["echo"]
[[standin.case]]
name = "c"
args = ["hi"]
"#,
    );
    std::fs::create_dir_all(dir.join("fakes")).unwrap();
    let fake = |says: &str| {
        let path = dir.join("fakes/echo");
        std::fs::write(&path, format!("#!/bin/sh\necho {says}\n")).unwrap();
        Command::new("chmod").arg("+x").arg(&path).status().unwrap();
    };
    fake("wrong");
    truefit_in(&dir, &["contract", "--real"]);
    let (_, out) = truefit_in(&dir, &["next", "--all"]);
    assert_eq!(out["counts"]["differing-case"], 1, "{out:#}");
    fake("\"$@\"");
    let (code, _) = truefit_in(&dir, &["contract", "--real"]);
    assert_eq!(code, Some(0));
    assert!(!dir.join(".truefit/echo.differ.json").exists());
    let (_, out) = truefit_in(&dir, &["next", "--all"]);
    let sha = &out["tasks"][0]["evidence"]["sha256"];
    assert_eq!(out["tasks"][0]["kind"], "standin-without-faults", "{out:#}");
    let toml = std::fs::read_to_string(dir.join("truefit.toml")).unwrap();
    let marked = toml.replace(
        "real = [\"echo\"]\n",
        &format!(
            "real = [\"echo\"]\nno_faults = {{ why = \"echo cannot fail\", sha256 = {sha} }}\n"
        ),
    );
    std::fs::write(dir.join("truefit.toml"), marked).unwrap();
    // Passed exactly the default fresh_days (30) ago: still fresh.
    let month = Command::new("date")
        .args(["-u", "-v-30d", "+%F"])
        .output()
        .unwrap()
        .stdout;
    let month = String::from_utf8(month).unwrap();
    let file = dir.join(".truefit/echo.json");
    let mut record: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    record["date"] = month.trim().into();
    std::fs::write(&file, record.to_string()).unwrap();
    let (code, out) = truefit_in(&dir, &["next", "--all"]);
    assert_eq!(code, Some(0), "{out:#}");
    assert_eq!(out["tasks"], serde_json::json!([]), "{out:#}");
    let notes = out["notes"].as_array().unwrap();
    assert_eq!(notes.len(), 1, "{out:#}");
    assert!(notes[0].as_str().unwrap().contains("in no git repo"));
    assert!(out["next"].as_str().unwrap().starts_with("nothing"));
    let (_, out) = truefit_in(&dir, &["next"]);
    assert!(out["task"].is_null());
}

#[test]
fn next_plan_gives_each_task_in_ringmaster_format_or_nothing() {
    let dir = config("next-plan", "");
    let file = dir.join("truefit.toml");
    let plan = |flags: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_truefit"))
            .arg("next")
            .args(flags)
            .current_dir(&dir)
            .output()
            .unwrap()
    };
    let empty = plan(&["--plan"]);
    assert!(empty.status.success(), "{empty:?}");
    assert!(empty.stdout.is_empty(), "{empty:?}");

    // Two tasks for the same stand-in and two independent ones of one kind.
    // Data in a name or path cannot add another task or header.
    let toml = concat!(
        include_str!("../testdata/missing/truefit.toml"),
        r#"
[[promise]]
name = "one"
says = "Keep one."
source = "SPEC.md:1"
[[promise]]
name = "two\n=== extra"
says = "Keep two."
source = "odd,\n=== extra\nkind: other"
"#
    );
    std::fs::write(&file, toml).unwrap();
    let (code, all) = truefit_in(&dir, &["next", "--all"]);
    assert_eq!(code, Some(0), "{all:#}");
    let tasks = all["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 4, "{all:#}");
    let out = plan(&["--plan"]);
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    assert_eq!(plan(&["--all", "--plan"]).stdout, out.stdout);
    assert_eq!(plan(&["--plan", "--all"]).stdout, out.stdout);
    let text = String::from_utf8(out.stdout).unwrap();
    let blocks: Vec<_> = text.strip_prefix("=== ").unwrap().split("\n=== ").collect();
    assert_eq!(blocks.len(), tasks.len(), "{text}");
    for (i, (block, task)) in blocks.iter().zip(tasks).enumerate() {
        let (header, body) = block.split_once("\n\n").unwrap();
        let kind = task["kind"].as_str().unwrap();
        let expected = [
            ".truefit/frobnicate.json",
            "/bin/echo, truefit.toml\nafter: truefit-stale-contract-1",
            "truefit.toml, SPEC.md",
            "truefit.toml",
        ][i];
        let name = format!("truefit-{kind}-{}", i + 1);
        assert_eq!(header, format!("{name}\nfiles: {expected}\nkind: {kind}"));
        assert!(body.contains("Read `truefit --help` first"), "{body}");
        for field in ["summary", "steps", "accept"] {
            let value = task[field].as_str().unwrap().replace('\n', " ");
            assert!(body.contains(&value), "{field}: {body}");
        }
        for field in ["files", "evidence"] {
            assert!(body.contains(&task[field].to_string()), "{field}: {body}");
        }
    }
    std::fs::write(file, "bad =").unwrap();
    for bad in [plan(&["--plan"]), plan(&["--plan", "--bad"])] {
        assert_eq!(bad.status.code(), Some(2), "{bad:?}");
        assert!(bad.stdout.is_empty());
        let faults: Value = serde_json::from_slice(&bad.stderr).unwrap();
        assert!(faults["error"][0]["fix"].is_string(), "{faults:#}");
    }
}

#[test]
fn next_gives_a_stale_contract_whose_real_program_is_missing() {
    let dir = sample("missing", "next-missing");
    let (code, out) = truefit_in(&dir, &["next", "--all"]);
    assert_eq!(code, Some(0), "{out:#}");
    assert_eq!(out["counts"]["stale-contract"], 1, "{out:#}");
    let why = out["tasks"][0]["summary"].as_str().unwrap();
    assert!(
        why.contains("`truefit-no-such-program` is not found here"),
        "{why}"
    );
}

#[test]
fn next_gives_a_stale_contract_whose_real_run_cannot_run_a_case_here() {
    let dir = config(
        "next-unready",
        r#"[[standin]]
name = "e"
run = ["/bin/echo"]
real = ["echo"]
[[standin.case]]
name = "ok"
args = ["hi"]
[[standin.case]]
name = "offline"
ready = ["false"]
needs = "a network that drops"
"#,
    );
    let (code, out) = truefit_in(&dir, &["next", "--all"]);
    assert_eq!(code, Some(0), "{out:#}");
    assert_eq!(out["counts"].get("differing-case"), None, "{out:#}");
    let stale = (out["tasks"].as_array().unwrap().iter())
        .find(|t| t["kind"] == "stale-contract")
        .unwrap_or_else(|| panic!("{out:#}"));
    let why = stale["summary"].as_str().unwrap();
    assert!(
        why.contains("could not run every case: case offline needs a network that drops"),
        "{why}"
    );
}

#[test]
fn a_real_run_in_next_past_real_limit_is_killed_and_the_contract_stays_stale() {
    let dir = config("real-limit", "");
    let pid = dir.join("hang.pid");
    let hang = dir.join("hang");
    std::fs::write(
        &hang,
        format!(
            "#!/bin/sh\nsleep 600 &\necho $! > {}\nwait\n",
            pid.display()
        ),
    )
    .unwrap();
    Command::new("chmod").arg("+x").arg(&hang).status().unwrap();
    std::fs::write(
        dir.join("truefit.toml"),
        format!(
            "[contract]\nreal_limit = 1\n[[standin]]\nname = \"slow\"\nrun = [\"/bin/echo\"]\nreal = [\"{}\"]\n[[standin.case]]\nname = \"c\"\n",
            hang.display()
        ),
    )
    .unwrap();
    let start = std::time::Instant::now();
    let (code, out) = truefit_in(&dir, &["next", "--all"]);
    assert!(start.elapsed().as_secs_f64() < 3.0, "{:?}", start.elapsed());
    assert_eq!(code, Some(0), "{out:#}");
    let stale = out["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["kind"] == "stale-contract")
        .unwrap_or_else(|| panic!("{out:#}"));
    let why = stale["summary"].as_str().unwrap();
    assert!(why.contains("real_limit (1 s)"), "{why}");
    let pid = std::fs::read_to_string(&pid).unwrap();
    let gone = (0..50).any(|_| {
        let alive = Command::new("kill")
            .args(["-0", pid.trim()])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success();
        std::thread::sleep(std::time::Duration::from_millis(20));
        !alive
    });
    assert!(gone, "its child is left running");
}
#[test]
fn next_without_declared_stand_in_places_says_so() {
    let dir = config("no-places", "");
    let (code, out) = truefit_in(&dir, &["next"]);
    assert_eq!(code, Some(0), "{out:#}");
    assert!(
        out["notes"][0]
            .as_str()
            .unwrap()
            .contains("[contract] standins")
    );
}

/// `truefit next`'s counts but the sim sample's promise and unbacked-model tasks.
fn but_promises(next: &Value) -> Value {
    let mut counts = next["counts"].clone();
    counts
        .as_object_mut()
        .unwrap()
        .retain(|kind, _| !kind.ends_with("-promise") && kind != "unbacked-model");
    counts
}

fn kept_seeds(dir: &Path) -> Vec<String> {
    let mut seeds: Vec<String> = std::fs::read_dir(dir.join(".truefit/seeds"))
        .into_iter()
        .flatten()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    seeds.sort();
    seeds
}

fn failing(out: &Value) -> Vec<Value> {
    out["new"]["failing"].as_array().unwrap().clone()
}

#[test]
fn sim_finds_the_sample_bug_keeps_its_seed_and_reruns_it_step_for_step() {
    let dir = sample("sim", "sim");
    let (code, out) = truefit_in(&dir, &["sim", "--seeds", "10"]);
    assert_eq!(code, Some(1), "{out:#}");
    assert_eq!(out["new"]["ran"], 10);
    let found = failing(&out);
    assert_eq!(out["new"]["passed"], 10 - found.len(), "{out:#}");
    let named: Vec<&Value> = out["new"]["seeds"].as_array().unwrap().iter().collect();
    assert_eq!(named.len(), 10, "{out:#}");
    let fails: Vec<&Value> = named
        .iter()
        .filter(|s| s["result"] == "fails")
        .map(|s| &s["seed"])
        .collect();
    assert_eq!(fails, found.iter().map(|f| &f["seed"]).collect::<Vec<_>>());
    assert!(
        !found.is_empty(),
        "three in four of the sample's seeds fail"
    );
    let seed = found[0]["seed"].as_str().unwrap();
    for f in &found {
        assert_eq!(f["result"], "fails", "{f:#}");
        assert_eq!(f["verdict"]["invariant"], "applied-once");
        assert_eq!(f["steps"], f["verdict"]["step"]);
    }
    assert_eq!(kept_seeds(&dir).len(), found.len());
    assert_eq!(found[0]["rerun"], format!("truefit sim --seed {seed}"));
    let file = dir.join(format!(".truefit/seeds/{seed}.json"));
    let record = std::fs::read(&file).unwrap();
    let kept: Value = serde_json::from_slice(&record).unwrap();
    assert_eq!(kept["verdict"], found[0]["verdict"]);
    assert!(kept["nondeterministic"].is_null());

    // Rerun: step for step as kept, so the record is untouched.
    let (code, again) = truefit_in(&dir, &["sim", "--seed", seed]);
    assert_eq!(code, Some(1), "{again:#}");
    assert_eq!(again["seed"]["result"], "fails");
    assert!(again["seed"].get("changed").is_none() && again["seed"].get("differs").is_none());
    assert_eq!(std::fs::read(&file).unwrap(), record);
    assert!(again["next"].as_str().unwrap().starts_with("fix the bug"));
    let (_, next) = truefit_in(&dir, &["next", "--all"]);
    assert_eq!(next["counts"]["failing-seed"], found.len(), "{next:#}");
    let task = &next["tasks"][0];
    assert_eq!(
        task["accept"],
        format!(
            "truefit sim --seed {}",
            kept_seeds(&dir)[0].trim_end_matches(".json")
        )
    );
    assert!(
        task["summary"]
            .as_str()
            .unwrap()
            .contains("invariant applied-once at step")
    );
    let (code, refused) = truefit_in(&dir, &["sim", "--forget", seed, "--why", "x"]);
    assert_eq!(code, Some(2), "a failing seed stays: {refused:#}");

    // Fixed: every kept seed reruns first, passes, and its new steps are kept.
    let queue = dir.join("queue.awk");
    let fixed = std::fs::read_to_string(&queue).unwrap().replace(
        "if (!(m in done)) applied[m]++",
        "if (!(m in done)) { applied[m]++; done[m] = 1 }",
    );
    std::fs::write(&queue, fixed).unwrap();
    let (code, out) = truefit_in(&dir, &["sim", "--seeds", "0"]);
    assert_eq!(code, Some(0), "{out:#}");
    assert_eq!(out["new"]["ran"], 0);
    let kept = out["kept"].as_array().unwrap();
    assert_eq!(kept.len(), found.len());
    assert!(
        kept.iter()
            .all(|k| k["result"] == "passes" && k["changed"]["line"].is_u64()),
        "{out:#}"
    );
    let (_, next) = truefit_in(&dir, &["next", "--all"]);
    assert_eq!(but_promises(&next), serde_json::json!({}), "{next:#}");
    let (code, out) = truefit_in(&dir, &["sim", "--seed", seed]);
    assert_eq!(code, Some(0), "{out:#}");
    assert!(out["seed"].get("changed").is_none());
    let (code, _) = truefit_in(&dir, &["sim", "--forget", seed, "--why", " "]);
    assert_eq!(code, Some(2), "a reason is needed");
    let (code, out) = truefit_in(&dir, &["sim", "--forget", seed, "--why", "fixed"]);
    assert_eq!(code, Some(0), "{out:#}");
    assert!(
        out["next"]
            .as_str()
            .unwrap()
            .contains(&format!("forget seed {seed}: fixed"))
    );
    assert!(!file.exists());
    let (code, out) = truefit_in(&dir, &["sim", "--forget", seed, "--why", "fixed"]);
    assert_eq!(code, Some(2), "{out:#}");
}

#[test]
fn sim_catches_a_nondeterministic_simulation_at_the_first_step_that_differs() {
    let dir = sample("sim", "nondet");
    let toml = std::fs::read_to_string(dir.join("truefit.toml")).unwrap();
    std::fs::write(
        dir.join("truefit.toml"),
        toml.replace("\"./sim\"", "\"./sim-nondeterministic\""),
    )
    .unwrap();
    let (code, out) = truefit_in(&dir, &["sim", "--seeds", "10"]);
    assert_eq!(code, Some(1), "{out:#}");
    let found = failing(&out);
    assert!(!found.is_empty());
    for f in &found {
        assert_eq!(f["result"], "nondeterministic", "{f:#}");
        let d = &f["differs"];
        assert_ne!(
            d["then"]["state"]["worker"], d["now"]["state"]["worker"],
            "{f:#}"
        );
        assert_eq!(d["then"]["event"], d["now"]["event"]);
    }
    assert!(
        out["next"]
            .as_str()
            .unwrap()
            .starts_with("make the simulation deterministic")
    );
    let (_, next) = truefit_in(&dir, &["next", "--all"]);
    assert_eq!(
        but_promises(&next),
        serde_json::json!({"nondeterministic-sim": 1}),
        "{next:#}"
    );
    assert_eq!(
        next["tasks"][0]["evidence"]["seeds"]
            .as_array()
            .unwrap()
            .len(),
        found.len()
    );
    let seed = found[0]["seed"].as_str().unwrap();
    let (code, out) = truefit_in(&dir, &["sim", "--seed", seed]);
    assert_eq!(code, Some(1));
    assert_eq!(out["seed"]["result"], "nondeterministic", "{out:#}");

    // Deterministic again: two reruns agree, so the flag clears and the bug remains.
    std::fs::write(dir.join("truefit.toml"), toml).unwrap();
    let (code, out) = truefit_in(&dir, &["sim", "--seeds", "0"]);
    assert_eq!(code, Some(1));
    assert!(
        out["kept"]
            .as_array()
            .unwrap()
            .iter()
            .all(|k| k["result"] == "fails" && k.get("differs").is_none()),
        "{out:#}"
    );
    let (_, next) = truefit_in(&dir, &["next", "--all"]);
    assert_eq!(
        but_promises(&next),
        serde_json::json!({"failing-seed": found.len()}),
        "{next:#}"
    );
}

#[test]
fn sim_runs_new_seeds_by_count_or_budget_and_stops_at_a_run_without_a_verdict() {
    let dir = config(
        "sim-script",
        "[sim]\nrun = [\"./s\", \"--seed\"]\nseeds = 3\n",
    );
    let script = dir.join("s");
    std::fs::write(
        &script,
        "#!/bin/sh\n[ \"$1\" = --seed ] || exit 9\necho '{\"step\":1}'\ncat verdict\n",
    )
    .unwrap();
    Command::new("chmod")
        .arg("+x")
        .arg(&script)
        .status()
        .unwrap();
    let verdict = |v: &str| std::fs::write(dir.join("verdict"), v).unwrap();
    verdict("{\"verdict\":\"pass\"}\n");
    let (code, out) = truefit_in(&dir, &["sim"]);
    assert_eq!(code, Some(0), "{out:#}");
    let new = &out["new"];
    assert_eq!(
        (&new["ran"], &new["passed"], &new["failing"]),
        (&3.into(), &3.into(), &serde_json::json!([]))
    );
    let seeds = new["seeds"].as_array().unwrap();
    assert_eq!(seeds.len(), 3, "every new seed is named: {out:#}");
    for s in seeds {
        assert_eq!(s["result"], "passes");
        let (code, again) = truefit_in(&dir, &["sim", "--seed", s["seed"].as_str().unwrap()]);
        assert_eq!(
            (code, &again["seed"]["result"]),
            (Some(0), &"passes".into()),
            "{again:#}"
        );
    }
    let (_, out) = truefit_in(&dir, &["sim", "--seeds", "2"]);
    assert_eq!(out["new"]["seeds"].as_array().unwrap().len(), 2, "{out:#}");
    assert!(out["next"].as_str().unwrap().starts_with("nothing"));
    let (_, out) = truefit_in(&dir, &["sim", "--budget", "0"]);
    assert_eq!(out["new"]["ran"], 1, "a budget runs at least one seed");
    let (_, out) = truefit_in(&dir, &["sim", "--budget", "0.2"]);
    assert!(out["new"]["ran"].as_u64().unwrap() > 1, "{out:#}");
    let (code, out) = truefit_in(&dir, &["sim", "--seed", "a-1_B"]);
    assert_eq!(code, Some(0), "{out:#}");
    assert_eq!(out["seed"]["result"], "passes");
    assert_eq!(out["seed"]["steps"], 1);
    assert!(kept_seeds(&dir).is_empty(), "a passing seed is not kept");

    verdict("{\"verdict\":\"fail\",\"invariant\":\"x\",\"step\":1}\n");
    let (code, out) = truefit_in(&dir, &["sim", "--seed", "k"]);
    assert_eq!(code, Some(1), "{out:#}");
    assert_eq!(kept_seeds(&dir), ["k.json"]);
    // Flagged nondeterministic once, it is confirmed by two runs, not by one alike.
    let file = dir.join(".truefit/seeds/k.json");
    let mut record: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    record["nondeterministic"] = serde_json::json!({"line": 1, "then": 1, "now": 2});
    std::fs::write(&file, record.to_string()).unwrap();
    let (_, out) = truefit_in(&dir, &["sim", "--seed", "k"]);
    assert_eq!(out["seed"]["result"], "fails", "{out:#}");
    verdict("boom\n");
    for args in [&["sim", "--seed", "k"][..], &["sim", "--seed", "new"]] {
        let (code, out) = truefit_in(&dir, args);
        assert_eq!(code, Some(1), "{out:#}");
        assert_eq!(out["seed"]["result"], "broken", "{out:#}");
        assert_eq!(out["seed"]["last_line"], "boom");
        assert!(
            out["next"]
                .as_str()
                .unwrap()
                .starts_with("make the simulation end every run")
        );
    }
    let (code, out) = truefit_in(&dir, &["sim", "--seeds", "5"]);
    assert_eq!(code, Some(1), "{out:#}");
    assert_eq!(out["kept"][0]["result"], "broken");
    assert_eq!(
        out["new"]["ran"], 1,
        "a broken run stops new seeds: {out:#}"
    );
    assert_eq!(kept_seeds(&dir), ["k.json"]);

    // Each `truefit sim` draws new seeds of its own.
    verdict("{\"verdict\":\"fail\"}\n");
    for _ in 0..2 {
        truefit_in(&dir, &["sim", "--seeds", "1"]);
    }
    assert_eq!(kept_seeds(&dir).len(), 3, "{:?}", kept_seeds(&dir));
    for seed in kept_seeds(&dir).iter().filter(|s| *s != "k.json") {
        std::fs::remove_file(dir.join(".truefit/seeds").join(seed)).unwrap();
    }

    // A kept seed that passes again stays kept; forgotten only while it can be removed.
    verdict("{\"verdict\":\"pass\"}\n");
    truefit_in(&dir, &["sim", "--seeds", "0"]);
    let seeds = dir.join(".truefit/seeds");
    Command::new("chmod")
        .arg("555")
        .arg(&seeds)
        .status()
        .unwrap();
    let (code, out) = truefit_in(&dir, &["sim", "--forget", "k", "--why", "w"]);
    Command::new("chmod")
        .arg("755")
        .arg(&seeds)
        .status()
        .unwrap();
    assert_eq!(code, Some(2), "{out:#}");
    assert!(
        out["error"][0]["fault"]
            .as_str()
            .unwrap()
            .starts_with("cannot remove")
    );
    assert_eq!(kept_seeds(&dir), ["k.json"]);
}

#[test]
fn sim_runs_20_new_seeds_by_default() {
    let dir = config(
        "sim-default",
        "[sim]\nrun = [\"/bin/sh\", \"-c\", \"echo '{\\\"verdict\\\":\\\"pass\\\"}'\"]\n",
    );
    let (code, out) = truefit_in(&dir, &["sim"]);
    assert_eq!(code, Some(0), "{out:#}");
    assert_eq!(out["new"]["ran"], 20);
}

#[test]
fn sim_faults_exit_2() {
    let unwritable = config(
        "sim-unwritable",
        "[sim]\nrun = [\"/bin/sh\", \"-c\", \"echo '{\\\"verdict\\\":\\\"fail\\\"}'\"]\n",
    );
    std::fs::write(unwritable.join(".truefit"), "a file, not a directory").unwrap();
    let sim = config("sim-args", "[sim]\nrun = [\"/bin/echo\"]\n");
    for (dir, args, says) in [
        (&*config("sim-none", ""), vec!["sim"], "no [sim]"),
        (
            &*config("sim-empty", "[sim]\nrun = []\n"),
            vec!["sim"],
            "[sim] run is empty",
        ),
        (
            &*config("sim-missing", "[sim]\nrun = [\"./nope\"]\n"),
            vec!["sim"],
            "not found",
        ),
        (
            &*config("sim-plain-file", "[sim]\nrun = [\"./truefit.toml\"]\n"),
            vec!["sim"],
            "cannot run",
        ),
        (
            &*unwritable,
            vec!["sim", "--seed", "1"],
            "cannot write .truefit/seeds/1.json",
        ),
        (&*sim, vec!["sim", "--seed", "a/b"], "is not a seed"),
        (
            &*sim,
            vec!["sim", "--forget", "", "--why", "w"],
            "is not a seed",
        ),
        (
            &*sim,
            vec!["sim", "--forget", "x", "--why", "w"],
            "is not kept",
        ),
        (&*sim, vec!["sim", "--seeds", "many"], "not a sim command"),
        (&*sim, vec!["sim", "--budget", "soon"], "not a sim command"),
        (&*sim, vec!["sim", "--frob"], "not a sim command"),
    ] {
        let (code, out) = truefit_in(dir, &args);
        assert_eq!(code, Some(2), "{args:?}: {out:#}");
        let fault = out["error"][0]["fault"].as_str().unwrap();
        assert!(fault.contains(says), "{args:?}: {out:#}");
        assert!(out["error"][0]["fix"].is_string());
    }
}

/// `testdata/sim` copied, with `./sim <seed>`'s records written to `<seed>.jsonl` there.
fn model_sample(tag: &str, seeds: &[&str]) -> Tmp {
    let dir = sample("sim", tag);
    for seed in seeds {
        let out = Command::new("./sim")
            .arg(seed)
            .current_dir(&dir)
            .output()
            .unwrap();
        std::fs::write(dir.join(format!("{seed}.jsonl")), out.stdout).unwrap();
    }
    dir
}

/// Under SYMMETRY, `states` is TLC's final count of distinct states (it once
/// answered 129 where TLC counted 892,402).
#[test]
fn model_states_are_tlcs_distinct_states_under_symmetry() {
    let dir = sample("symmetry", "symmetry");
    let (code, out) = truefit_in(&dir, &["model"]);
    assert_eq!(code, Some(0), "{out:#}");
    let counters = &out["models"][0];
    // Up to the five workers' permutations: C(14,5) = 2002 multisets of counts 0..9.
    assert_eq!(
        (&counters["result"], &counters["states"], &counters["depth"]),
        (&"passes".into(), &2002.into(), &46.into()),
        "{out:#}"
    );
    // Its time, to the hundredth of a second: a run under a second is not 0.
    let seconds = counters["seconds"].as_f64().unwrap();
    assert!(seconds > 0.0 && seconds < 60.0, "{out:#}");
}

/// TLC unpacks each standard module it reads into java.io.tmpdir
/// (`Naturals.tla` there) and deletes it on exit, so two runs sharing one read
/// each other's half-written or deleted modules ("Module-Table lookup
/// failure"). Each run has its own: the sample's passing check runs twice at
/// once, both pass, and the host's shared temp dir (here a private stand-in
/// for it, set as JVM-wide default through JAVA_TOOL_OPTIONS) is never
/// written or emptied. The race itself is rare (3 of 50 runs here without the
/// fix), so the untouched module is what fails at once if a run shares the
/// temp dir again.
#[test]
fn model_checks_the_sample_with_the_pinned_tlc_two_at_once_each_in_its_own_temp_dir_and_names_a_broken_property()
 {
    let dir = model_sample("model", &[]);
    // Without its `limit`, a model has 300 seconds.
    let toml = std::fs::read_to_string(dir.join("truefit.toml")).unwrap();
    let toml: Vec<&str> = toml
        .lines()
        .filter(|l| !l.starts_with("limit = "))
        .collect();
    std::fs::write(dir.join("truefit.toml"), toml.join("\n")).unwrap();
    let shared = dir.join("shared-tmp");
    std::fs::create_dir_all(&shared).unwrap();
    let planted = shared.join("Naturals.tla");
    std::fs::write(&planted, "another run's module, half written").unwrap();
    let pair: Vec<_> = (0..2)
        .map(|_| {
            Command::new(env!("CARGO_BIN_EXE_truefit"))
                .arg("model")
                .current_dir(&dir)
                .env(
                    "JAVA_TOOL_OPTIONS",
                    format!("{} -Djava.io.tmpdir={}", tlc_jvm(), shared.display()),
                )
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    for child in pair {
        let run = child.wait_with_output().unwrap();
        let out: Value = serde_json::from_slice(&run.stdout).unwrap_or(Value::Null);
        assert_eq!(
            run.status.code(),
            Some(0),
            "both runs at once pass: {out:#}"
        );
        let queue = &out["models"][0];
        assert_eq!(
            (&queue["name"], &queue["result"]),
            (&"queue".into(), &"passes".into()),
            "both runs at once pass: {out:#}"
        );
        assert_eq!((&queue["states"], &queue["depth"]), (&7.into(), &4.into()));
        assert_eq!(queue["limit"], 300);
        assert_eq!(out["tlc"]["version"], "1.7.4");
        assert!(
            out["tlc"]["jar"]
                .as_str()
                .unwrap()
                .ends_with(".local/share/truefit/tlc/1.7.4/tla2tools.jar")
        );
        // Its committed traces held: the accept trace allowed, the reject trace breaking AppliedOnce.
        let traces = &queue["traces"];
        assert_eq!(
            traces["accept"][0]["file"],
            ".truefit/traces/queue/accept/1.jsonl"
        );
        assert_eq!(traces["accept"][0]["result"], "allowed");
        let reject = &traces["reject"][0];
        assert_eq!(
            (
                &reject["result"],
                &reject["step"],
                &reject["breaks"],
                &reject["breaks_at"]
            ),
            (
                &"disallowed".into(),
                &3.into(),
                &"AppliedOnce".into(),
                &3.into()
            ),
            "{out:#}"
        );
    }
    let record: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join(".truefit/models/queue.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(record["result"], "passes");
    assert!(record["commit"].is_null(), "in no git repo: {record:#}");
    assert_eq!(record["traces"]["reject"][0]["breaks"], "AppliedOnce");
    assert_eq!(
        std::fs::read_to_string(&planted).ok().as_deref(),
        Some("another run's module, half written"),
        "a TLC run wrote or deleted a module in the shared temp dir"
    );
    // A run that finds what the record says leaves it as it is, so a gate
    // that runs the models leaves the tree as clean as it found it.
    let mut earlier = record.clone();
    earlier["date"] = "2026-01-02".into();
    earlier["commit"] = "0000000".into();
    let earlier = format!("{earlier:#}\n");
    std::fs::write(dir.join(".truefit/models/queue.json"), &earlier).unwrap();
    let (code, out) = truefit_c1_in(&dir, &["model", "queue"]);
    assert_eq!(code, Some(0), "{out:#}");
    assert_eq!(
        std::fs::read_to_string(dir.join(".truefit/models/queue.json")).unwrap(),
        earlier
    );
    // The design's bug, put in the model: a redelivered message is applied again.
    let spec = std::fs::read_to_string(dir.join("Queue.tla")).unwrap();
    std::fs::write(
        dir.join("Queue.tla"),
        spec.replace("IF head \\in done", "IF FALSE"),
    )
    .unwrap();
    let (code, out) = truefit_c1_in(&dir, &["model", "queue"]);
    assert_eq!(code, Some(1), "{out:#}");
    let queue = &out["models"][0];
    assert_eq!(queue["result"], "fails");
    assert_eq!(queue["error"], "Invariant AppliedOnce is violated.");
    let behaviour = queue["behaviour"].as_array().unwrap();
    assert_eq!(behaviour[0]["action"], "Initial predicate");
    assert!(
        behaviour[1]["action"]
            .as_str()
            .unwrap()
            .starts_with("ApplyCrash")
    );
    assert_eq!(behaviour.last().unwrap()["state"]["applied"], "<<2, 0, 0>>");
    assert!(queue["output"].is_null());
    // Too permissive: it allows the committed run that applies a message twice.
    assert_eq!(queue["traces"]["reject"][0]["result"], "allowed", "{out:#}");
    assert!(
        queue["wrong"][0]
            .as_str()
            .unwrap()
            .contains("too permissive")
    );
    assert!(
        out["next"]
            .as_str()
            .unwrap()
            .contains("never weaken the property")
    );
    // A spec TLC cannot parse is broken, its output the fault to correct.
    std::fs::write(
        dir.join("Queue.tla"),
        "---- MODULE Queue ----\nVARIABLE\n====\n",
    )
    .unwrap();
    let (code, out) = truefit_c1_in(&dir, &["model", "queue"]);
    assert_eq!(code, Some(1), "{out:#}");
    let queue = &out["models"][0];
    assert_eq!(queue["result"], "broken", "{out:#}");
    assert!(
        queue["output"]
            .as_str()
            .unwrap()
            .contains("Parsing or semantic analysis failed")
    );
    // Its committed traces with it: broken, not disallowed, and breaking nothing.
    let file = ".truefit/traces/queue/reject/3.jsonl";
    let wrong = &queue["wrong"];
    assert_eq!(
        wrong[1],
        format!("reject trace {file} is broken"),
        "{out:#}"
    );
    let unread = format!("reject trace {file}: its invariants' check is broken: Error: Parsing");
    assert!(wrong[2].as_str().unwrap().starts_with(&unread), "{out:#}");
    assert!(
        out["next"]
            .as_str()
            .unwrap()
            .contains("TLC could not check a model: correct the spec or config"),
        "{out:#}"
    );
}

/// The sample with `accepts` copies of its accept trace and no reject trace,
/// and on PATH a stand-in `java` that answers `answer` to every TLC run, after
/// it has held its place in `alive/` for a moment. Each run appends to
/// `alive.log` how many were alive with it.
fn model_with_stand_in_java(tag: &str, accepts: usize, answer: &str) -> (Tmp, String) {
    let dir = model_sample(tag, &[]);
    let traces = dir.join(".truefit/traces/queue");
    std::fs::remove_dir_all(traces.join("reject")).unwrap();
    let one = std::fs::read(traces.join("accept/1.jsonl")).unwrap();
    for i in 2..=accepts {
        std::fs::write(traces.join(format!("accept/{i:02}.jsonl")), &one).unwrap();
    }
    let alive = dir.join("alive");
    std::fs::create_dir_all(&alive).unwrap();
    let path = stand_in_java(
        &dir,
        &format!(
            "mkdir {a}/$$\nls {a} | wc -l >> {a}.log\nsleep 0.3\nrmdir {a}/$$\nprintf '{answer}'\n",
            a = alive.display()
        ),
    );
    (dir, path)
}

/// A PATH whose `java` is the shell script `body`, written in `dir`.
fn stand_in_java(dir: &Path, body: &str) -> String {
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let java = bin.join("java");
    std::fs::write(&java, format!("#!/bin/sh\n{body}")).unwrap();
    let ok = Command::new("chmod").arg("+x").arg(&java).status().unwrap();
    assert!(ok.success());
    format!("{}:{}", bin.display(), std::env::var("PATH").unwrap())
}

/// What TLC answers on the sample as committed, without a JVM: the model
/// passes, its accept trace is allowed, and its reject trace (the one with a
/// crash) is disallowed at step 3 and breaks AppliedOnce. The at-once test
/// holds the real TLC to the same answers.
const SAMPLE_TLC: &str = r#"for spec; do :; done
completed='Model checking completed. No error has been found.'
case $(cat "$spec" "${spec%.tla}.cfg") in
*crash*'INVARIANT TruefitUnfinished'*)
  echo "$completed"
  echo 'The depth of the complete state graph search is 3.' ;;
*'INVARIANT TruefitUnfinished'*) echo 'Error: Invariant TruefitUnfinished is violated.' ;;
*'MODULE TruefitTrace'*) echo 'Error: Invariant AppliedOnce is violated.' ;;
*) echo "$completed" ;;
esac
"#;

/// A model's checks, one JVM each, run at most four (or the
/// host's CPUs) at once, each answered in its trace's place.
#[test]
fn a_models_checks_run_at_most_the_bound_at_once_and_answer_as_one_at_a_time() {
    let bound = std::thread::available_parallelism().unwrap().get().min(4);
    // TLC's check passes; each trace check reaches the trace's end.
    let (dir, path) = model_with_stand_in_java(
        "model-bound",
        bound + 3,
        "Model checking completed. No error has been found.\\nError: Invariant TruefitUnfinished is violated.\\n",
    );
    let (code, out) = answer(
        Command::new(env!("CARGO_BIN_EXE_truefit"))
            .arg("model")
            .current_dir(&dir)
            .env("PATH", path),
    );
    assert_eq!(code, Some(0), "{out:#}");
    let queue = &out["models"][0];
    assert_eq!(queue["result"], "passes", "{out:#}");
    let files: Vec<&str> = queue["traces"]["accept"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            assert_eq!(t["result"], "allowed", "{t:#}");
            t["file"].as_str().unwrap()
        })
        .collect();
    let mut sorted = files.clone();
    sorted.sort();
    assert_eq!((files.len(), &files), (bound + 3, &sorted));
    // Without a reject trace the model still passes; its promises are unbacked.
    assert_eq!(queue["traces"]["reject"], serde_json::json!([]));
    truefit_in(&dir, &["sim", "--seeds", "20"]);
    let (_, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(out["promises"][0]["status"], "unbacked", "{out:#}");
    let why = out["promises"][0]["why"].as_str().unwrap();
    assert!(
        why.contains("no reject trace it disallows that breaks `applied-once`"),
        "{why}"
    );
    let log = std::fs::read_to_string(dir.join("alive.log")).unwrap();
    let alive: Vec<usize> = log.lines().map(|l| l.trim().parse().unwrap()).collect();
    assert_eq!(alive.len(), bound + 4, "TLC's run and each trace's: {log}");
    let most = *alive.iter().max().unwrap();
    assert!(most <= bound, "{most} JVMs at once, past {bound}: {log}");
    assert!(most > 1, "they ran one at a time: {log}");
}

/// A check that panics is a fault naming its trace, exit 2, not
/// a panic of truefit. Here TLC says the search ended past the trace's last
/// record, which reads past the trace's records.
#[test]
fn a_check_that_panics_is_a_fault_naming_its_trace() {
    let (dir, path) = model_with_stand_in_java(
        "model-panic",
        1,
        "Model checking completed. No error has been found.\\nThe depth of the complete state graph search is 99.\\n",
    );
    let (code, out) = answer(
        Command::new(env!("CARGO_BIN_EXE_truefit"))
            .arg("model")
            .current_dir(&dir)
            .env("PATH", path),
    );
    assert_eq!(code, Some(2), "{out:#}");
    let fault = out["error"][0]["fault"].as_str().unwrap();
    assert!(
        fault.starts_with("the check of trace .truefit/traces/queue/accept/1.jsonl panicked: "),
        "{out:#}"
    );
    assert!(out["error"][0]["fix"].is_string(), "{out:#}");
}

#[test]
fn a_trace_the_model_allows_passes_and_one_it_does_not_names_its_first_disallowed_step() {
    // Seed 1 runs every message once, its records one JSON line each.
    let dir = model_sample("trace", &["1"]);
    let (code, out) = truefit_c1_in(&dir, &["model", "--trace", "1.jsonl"]);
    assert_eq!(code, Some(0), "{out:#}");
    assert_eq!(out["trace"]["result"], "allowed");
    assert_eq!(out["trace"]["records"], 3);
    // Seed 3 crashes after applying message 2 and, redelivered, applies it
    // again at step 3; its kept seed is a trace as it is.
    let (code, _) = truefit_in(&dir, &["sim", "--seed", "3"]);
    assert_eq!(code, Some(1));
    let (code, out) = truefit_c1_in(
        &dir,
        &["model", "queue", "--trace", ".truefit/seeds/3.json"],
    );
    assert_eq!(code, Some(1), "{out:#}");
    let t = &out["trace"];
    assert_eq!(
        (&t["result"], &t["step"], &t["records"]),
        (&"disallowed".into(), &3.into(), &3.into())
    );
    assert_eq!(t["record"]["event"], "apply 2, ack");
    assert_eq!(t["after"]["event"], "apply 2, crash");
    // Its first record disallowed: nothing after; a quote, backslash or newline in a record is no TLA+ fault.
    std::fs::write(
        dir.join("first.jsonl"),
        r#"{"step":1,"state":{"applied":[0,1,0],"next":1},"note":"a \"quote\", a back\\slash\nand a line"}"#,
    )
    .unwrap();
    let (_, out) = truefit_c1_in(&dir, &["model", "--trace", "first.jsonl"]);
    assert_eq!(
        (&out["trace"]["step"], &out["trace"]["after"]),
        (&1.into(), &Value::Null),
        "{out:#}"
    );
    // A mapping TLC cannot read a record by is broken, not disallowed.
    let toml = std::fs::read_to_string(dir.join("truefit.toml")).unwrap();
    std::fs::write(
        dir.join("truefit.toml"),
        toml.replace("r.state.next", "r.state.nope"),
    )
    .unwrap();
    let (code, out) = truefit_c1_in(&dir, &["model", "--trace", "1.jsonl"]);
    assert_eq!(code, Some(1), "{out:#}");
    assert_eq!(out["trace"]["result"], "broken");
    assert!(
        out["trace"]["output"].as_str().unwrap().contains("nope"),
        "{out:#}"
    );
    assert!(
        out["next"]
            .as_str()
            .unwrap()
            .starts_with("correct [model.trace]")
    );
}

#[test]
fn a_model_holds_its_committed_traces_an_accept_allowed_and_a_reject_that_breaks_the_promise() {
    // Its passing run, the accept trace allowed and the reject trace breaking AppliedOnce: the at-once test. Its TLC runs C1 only.
    let dir = model_sample("backed", &[]);
    let spec = std::fs::read_to_string(dir.join("Queue.tla")).unwrap();
    let fails = |changed: &str, naming: &str| {
        std::fs::write(dir.join("Queue.tla"), changed).unwrap();
        let (code, out) = truefit_c1_in(&dir, &["model", "queue"]);
        assert_eq!(code, Some(1), "{out:#}");
        let error = out["models"][0]["error"].as_str().unwrap();
        assert!(error.contains(naming), "{out:#}");
        assert!(
            out["next"]
                .as_str()
                .unwrap()
                .contains("never weaken the property")
        );
        error.to_string()
    };
    // The property weakened: TLC passes, but the run that breaks it is no longer caught.
    let weak = fails(
        &spec.replace("applied[m] <= 1", "applied[m] <= 2"),
        ".truefit/traces/queue/reject/3.jsonl",
    );
    assert!(weak.contains("too weak"), "{weak}");
    // A guard too strict: the real run's last ack is no step of it.
    let strict = fails(
        &spec.replace("ApplyAck == /\\ head <= N", "ApplyAck == /\\ head < N"),
        ".truefit/traces/queue/accept/1.jsonl is disallowed at step 3",
    );
    assert!(!strict.contains("reject"), "{strict}");
    truefit_in(&dir, &["sim", "--seeds", "20"]);
    let why = |dir: &Path| {
        let (_, out) = truefit_in(dir, &["promise"]);
        assert_eq!(out["promises"][0]["status"], "unbacked", "{out:#}");
        out["promises"][0]["why"].as_str().unwrap().to_string()
    };
    // A failed check backs nothing, nor a record with no accept trace allowed.
    let failed = why(&dir);
    assert!(failed.contains("its last check fails"), "{failed}");
    assert!(failed.contains("no accept trace it allows"), "{failed}");
    std::fs::write(dir.join("Queue.tla"), &spec).unwrap();
    // A reject trace that breaks another invariant (TypeOK: a head past N + 1) backs not this promise.
    // (No reject trace at all: the bound test, whose stand-in TLC passes.)
    let reject = dir.join(".truefit/traces/queue/reject");
    std::fs::remove_dir_all(&reject).unwrap();
    std::fs::create_dir_all(&reject).unwrap();
    std::fs::write(
        reject.join("head.jsonl"),
        r#"{"step":1,"state":{"applied":[0,0,0],"next":9}}"#,
    )
    .unwrap();
    let (code, out) = truefit_c1_in(&dir, &["model"]);
    assert_eq!(code, Some(0), "{out:#}");
    assert_eq!(out["models"][0]["traces"]["reject"][0]["breaks"], "TypeOK");
    assert!(why(&dir).contains("no reject trace it disallows that breaks `applied-once`"));
    // A record of other inputs backs nothing.
    std::fs::write(dir.join("Queue.tla"), spec + "\\* a change\n").unwrap();
    assert!(why(&dir).contains("changed since its last `truefit model`"));
}

/// A config's PROPERTY is broken by a reject trace read as the whole run:
/// its records, then nothing more. `Moves` (`~>`) breaks where the run ends
/// owing, and so backs its promise; a run that meets it before its end,
/// fair to its last record, breaks nothing. `OneAtATime`, an action property
/// (`[][A => B]_vars`), breaks at the step that breaks it, read as an
/// invariant's violation. Both traces in one check, so the model's own run
/// and its accept trace's are paid once.
#[test]
fn a_reject_trace_breaks_a_leads_to_property_at_its_end_and_an_action_property_at_its_step() {
    let dir = config(
        "property",
        "[[model]]\nname = \"line\"\nspec = \"Line.tla\"\nconfig = \"Line.cfg\"\nlimit = 60\ncommit = \"x\"\n\
         covers = [{ action = \"Next\", file = \"c\", function = \"f\" }]\n\
         [model.trace]\nx = \"r.state.x\"\n\
         [[promise]]\nname = \"moves\"\nsays = \"An asked landing is always served.\"\nsource = \"SPEC.md:1\"\ncheck = [\"model line\"]\n",
    );
    std::fs::write(dir.join("SPEC.md"), "An asked landing is always served.\n").unwrap();
    std::fs::write(
        dir.join("Line.tla"),
        "---- MODULE Line ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\n\
         Next == x' = (x + 1) % 3\n\
         Spec == Init /\\ [][Next]_x /\\ WF_x(Next)\nTypeOK == x \\in 0..2\n\
         Sane == [](x \\in 0..2)\nMoves == (x = 1) ~> (x = 2)\n\
         OneAtATime == [][x = 0 => x' = 1]_x\n====\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("Line.cfg"),
        "SPECIFICATION Spec\nINVARIANT TypeOK\nPROPERTY Sane Moves OneAtATime\n",
    )
    .unwrap();
    let traces = dir.join(".truefit/traces/line");
    let run = |xs: &[u8]| -> String {
        let lines: Vec<String> = (xs.iter().enumerate())
            .map(|(i, x)| format!("{{\"step\":{},\"state\":{{\"x\":{x}}}}}", i + 1))
            .collect();
        lines.join("\n") + "\n"
    };
    for kind in ["accept", "reject"] {
        std::fs::create_dir_all(traces.join(kind)).unwrap();
    }
    std::fs::write(traces.join("accept/served.jsonl"), run(&[1, 2, 0])).unwrap();
    // Asked, then dropped: no step of the model, and the run ends owing.
    std::fs::write(traces.join("reject/dropped.jsonl"), run(&[1, 0])).unwrap();
    // Back to 0 and on to 2: the third record skips 1.
    std::fs::write(traces.join("reject/skips.jsonl"), run(&[1, 0, 2])).unwrap();
    let (code, out) = truefit_c1_in(&dir, &["model", "line"]);
    assert_eq!(code, Some(0), "{out:#}");
    for (i, (what, breaks, at)) in [
        ("a run that ends owing", "Moves", 2),
        ("a step that breaks an action property", "OneAtATime", 3),
    ]
    .into_iter()
    .enumerate()
    {
        let reject = &out["models"][0]["traces"]["reject"][i];
        assert_eq!(
            (&reject["result"], &reject["breaks"], &reject["breaks_at"]),
            (&"disallowed".into(), &breaks.into(), &at.into()),
            "{what}: {out:#}"
        );
    }
    let (_, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(out["promises"][0]["status"], "checked", "{out:#}");
    // Dropped, asked again and served before its end: it owes nothing.
    std::fs::remove_file(traces.join("reject/skips.jsonl")).unwrap();
    std::fs::write(traces.join("reject/dropped.jsonl"), run(&[1, 0, 1, 2])).unwrap();
    let (code, out) = truefit_c1_in(&dir, &["model", "line"]);
    assert_eq!(code, Some(1), "{out:#}");
    let reject = &out["models"][0]["traces"]["reject"][0];
    assert!(reject["breaks"].is_null(), "{out:#}");
    assert!(
        out["models"][0]["wrong"][0]
            .as_str()
            .unwrap()
            .contains("breaks none"),
        "{out:#}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A counterexample found under a config beyond the committed one is kept
/// with `--keep`, rerun by every `truefit model` (reported, never failing
/// its exit), and asked for by `truefit next` until it passes or is marked.
#[test]
fn a_counterexample_beyond_the_committed_config_is_kept_rerun_and_asked_for_until_fixed_or_marked()
{
    let dir = config(
        "counterexample",
        "[[model]]\nname = \"count\"\nspec = \"Count.tla\"\nconfig = \"Count.cfg\"\nlimit = 60\ncommit = \"x\"\ncovers = [{ action = \"Next\", file = \"c\", function = \"f\" }]\n",
    );
    let spec = |guard: &str| {
        format!(
            "---- MODULE Count ----\nEXTENDS Naturals\nCONSTANT Max\nVARIABLE x\nInit == x = 0\nNext == x < Max /\\ {guard} x' = x + 1\nSmall == x <= 3\n====\n"
        )
    };
    std::fs::write(dir.join("Count.tla"), spec("")).unwrap();
    let cfg = |max: u32| {
        format!(
            "CONSTANT Max = {max}\nINIT Init\nNEXT Next\nINVARIANT Small\nCHECK_DEADLOCK FALSE\n"
        )
    };
    std::fs::write(dir.join("Count.cfg"), cfg(3)).unwrap();
    std::fs::write(dir.join("Deep.cfg"), cfg(6)).unwrap();
    let kept = dir.join(".truefit/counterexamples/count");
    // Under another config without `--keep`, it is reported and not kept.
    let (code, out) = truefit_c1_in(&dir, &["model", "count", "--config", "Deep.cfg"]);
    assert_eq!(
        (code, &out["model"]["result"]),
        (Some(1), &"fails".into()),
        "{out:#}"
    );
    assert!(out["next"].as_str().unwrap().contains("--keep"), "{out:#}");
    assert!(!kept.exists());
    let keep = [
        "model", "count", "--config", "Deep.cfg", "--keep", "--limit", "60",
    ];
    let (code, out) = truefit_c1_in(&dir, &keep);
    assert_eq!(code, Some(1), "{out:#}");
    let file = out["model"]["kept"].as_str().unwrap().to_string();
    let record: Value = serde_json::from_slice(&std::fs::read(dir.join(&file)).unwrap()).unwrap();
    assert_eq!(record["invariant"], "Small");
    assert_eq!(record["config"], cfg(6));
    assert!(
        record["behaviour"].as_array().unwrap().len() > 3,
        "{record:#}"
    );
    assert!(record["by"].as_str().unwrap().starts_with("truefit "));
    let hash = record["hash"].as_str().unwrap().to_string();
    assert!(
        hash.len() == 12 && hash.chars().all(|c| c.is_ascii_hexdigit()),
        "{hash}"
    );
    assert_eq!(file, format!(".truefit/counterexamples/count/{hash}.json"));
    // `truefit model` reruns it beside the committed config: it fails, and
    // the exit is still the committed config's.
    let (code, out) = truefit_c1_in(&dir, &["model"]);
    assert_eq!(code, Some(0), "{out:#}");
    let rerun = &out["models"][0]["counterexamples"][0];
    assert_eq!(
        (&rerun["result"], &rerun["hash"]),
        (&"fails".into(), &hash.as_str().into()),
        "{out:#}"
    );
    assert!(
        out["next"]
            .as_str()
            .unwrap()
            .contains("kept counterexample"),
        "{out:#}"
    );
    let (_, out) = truefit_in(&dir, &["next", "--all"]);
    assert_eq!(
        out["counts"],
        serde_json::json!({"counterexample": 1}),
        "{out:#}"
    );
    let task = &out["tasks"][0];
    assert_eq!(task["accept"], "truefit model count");
    assert_eq!(task["evidence"]["hash"], hash.as_str());
    assert!(
        task["steps"]
            .as_str()
            .unwrap()
            .contains(&format!("--mark {hash} not"))
    );
    // A `not` mark, with the owner's decision, silences it.
    let (code, out) = truefit_in(&dir, &["promise", "--mark", &hash, "not"]);
    assert_eq!(code, Some(2), "{out:#}");
    let (code, out) = truefit_in(
        &dir,
        &[
            "promise",
            "--mark",
            &hash,
            "not",
            "--why",
            "allowed: the owner decided so",
        ],
    );
    assert_ne!(code, Some(2), "{out:#}");
    let (_, out) = truefit_in(&dir, &["next", "--all"]);
    assert_eq!(out["counts"], serde_json::json!({}), "{out:#}");
    // What a mark changes is truefit's report, so a stand-in TLC answers here
    // as the real one just did: the committed config passes, the kept one fails.
    let on_stand_in = |java: &str, args: &[&str]| {
        answer(
            Command::new(env!("CARGO_BIN_EXE_truefit"))
                .args(args)
                .current_dir(&dir)
                .env("PATH", stand_in_java(&dir, java)),
        )
    };
    let (_, out) = on_stand_in(
        "case \"$*\" in\n\
         *TruefitConfig.cfg*) printf 'Error: Invariant Small is violated.\\nState 1: <Initial predicate>\\nx = 4\\n' ;;\n\
         *) echo 'Model checking completed. No error has been found.' ;;\nesac\n",
        &["model"],
    );
    assert_eq!(
        out["models"][0]["counterexamples"][0]["mark"], "not",
        "{out:#}"
    );
    assert!(
        !out["next"]
            .as_str()
            .unwrap()
            .contains("kept counterexample"),
        "{out:#}"
    );
    let last = |dir: &Path| {
        let r: Value = serde_json::from_slice(&std::fs::read(dir.join(&file)).unwrap()).unwrap();
        r["last"].clone()
    };
    assert_eq!(last(&dir)["error"], "Invariant Small is violated.");
    std::fs::remove_dir_all(dir.join(".truefit/marks")).unwrap();
    // Fixed in the design, it passes, and next asks for nothing.
    std::fs::write(dir.join("Count.tla"), spec("x < 3 /\\")).unwrap();
    let (code, out) = truefit_c1_in(&dir, &["model"]);
    assert_eq!(code, Some(0), "{out:#}");
    assert_eq!(
        out["models"][0]["counterexamples"][0]["result"], "passes",
        "{out:#}"
    );
    assert_eq!(last(&dir), serde_json::json!({"result": "passes"}));
    assert!(
        !out["next"]
            .as_str()
            .unwrap()
            .contains("kept counterexample"),
        "{out:#}"
    );
    let (_, out) = truefit_in(&dir, &["next", "--all"]);
    assert_eq!(out["counts"], serde_json::json!({}), "{out:#}");
    // Passing under the other config too, it passes, and asks for nothing.
    let (code, out) = truefit_c1_in(&dir, &["model", "count", "--config", "Deep.cfg"]);
    assert_eq!(
        (code, &out["model"]["result"]),
        (Some(0), &"passes".into()),
        "{out:#}"
    );
    assert!(
        out["next"]
            .as_str()
            .unwrap()
            .contains("passes under Deep.cfg too"),
        "{out:#}"
    );
    // A config TLC cannot finish within the limit says so (that a real TLC is
    // killed at its limit, the past-its-limit test holds).
    let (code, out) = on_stand_in(
        "while :; do :; done\n",
        &["model", "count", "--config", "Deep.cfg", "--limit", "1"],
    );
    assert_eq!(
        (code, &out["model"]["result"]),
        (Some(1), &"timed out".into()),
        "{out:#}"
    );
    assert!(
        out["next"].as_str().unwrap().contains("larger `--limit`"),
        "{out:#}"
    );
    // A config TLC cannot check (an invariant the spec lacks) says to correct it.
    std::fs::write(dir.join("Bad.cfg"), cfg(6).replace("Small", "Nowhere")).unwrap();
    let (code, out) = truefit_c1_in(&dir, &["model", "count", "--config", "Bad.cfg"]);
    assert_eq!(
        (code, &out["model"]["result"]),
        (Some(1), &"broken".into()),
        "{out:#}"
    );
    assert!(
        out["next"]
            .as_str()
            .unwrap()
            .contains("correct it by its `output`"),
        "{out:#}"
    );
    let (code, out) = truefit_in(
        &dir,
        &["model", "count", "--config", "Deep.cfg", "--limit", "0"],
    );
    assert_eq!(code, Some(2), "{out:#}");
    // Refused before TLC runs: an undeclared model, a config it cannot
    // read, a flag it does not know; each fault says how to fix it.
    let refused = |args: &[&str], fault: &str, fix: &str| {
        let (code, out) = truefit_in(&dir, args);
        assert_eq!(code, Some(2), "{args:?}: {out:#}");
        let e = &out["error"][0];
        assert!(e["fault"].as_str().unwrap().contains(fault), "{out:#}");
        assert!(e["fix"].as_str().unwrap().contains(fix), "{out:#}");
    };
    refused(
        &["model", "other", "--config", "Deep.cfg", "--keep"],
        "no model `other`",
        "name a [[model]]",
    );
    refused(
        &["model", "count", "--config", "None.cfg"],
        "cannot read config None.cfg",
        "name a TLC config file",
    );
    refused(
        &["model", "count", "--config", "Deep.cfg", "--deep"],
        "is not a model command",
        "--config <cfg> [--keep]",
    );
}

/// The limit counts TLC's CPU time, not the time that passed: a TLC that gets
/// little CPU (as on a busy host; here it sleeps) for longer than its limit
/// still answers.
#[test]
fn a_model_that_gets_little_cpu_for_longer_than_its_limit_is_not_timed_out() {
    let dir = config("model-starved", COUNT_WITHIN_1_S);
    std::fs::write(dir.join("Count.tla"), "").unwrap();
    std::fs::write(dir.join("Count.cfg"), "").unwrap();
    let java = "sleep 1.2\necho 'Model checking completed. No error has been found.'\n";
    let (code, out) = answer(
        Command::new(env!("CARGO_BIN_EXE_truefit"))
            .arg("model")
            .current_dir(&dir)
            .env("PATH", stand_in_java(&dir, java)),
    );
    let count = &out["models"][0];
    assert_eq!(
        (code, &count["result"]),
        (Some(0), &"passes".into()),
        "{out:#}"
    );
    assert!(count["seconds"].as_f64().unwrap() > 1.0, "{out:#}");
    assert!(count["cpu_seconds"].as_f64().unwrap() < 1.0, "{out:#}");
}

const COUNT_WITHIN_1_S: &str = "[[model]]\nname = \"count\"\nspec = \"Count.tla\"\nconfig = \"Count.cfg\"\nlimit = 1\ncommit = \"x\"\ncovers = [{ action = \"Next\", file = \"c\", function = \"f\" }]\n";

#[test]
fn a_model_past_its_limit_is_timed_out() {
    let dir = config("model-limit", COUNT_WITHIN_1_S);
    std::fs::write(dir.join("Count.tla"), "---- MODULE Count ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == x' = x + 1\n====\n").unwrap();
    std::fs::write(dir.join("Count.cfg"), "INIT Init\nNEXT Next\n").unwrap();
    let start = std::time::Instant::now();
    let (code, out) = truefit_in(&dir, &["model"]);
    assert_eq!(code, Some(1), "{out:#}");
    assert_eq!(out["models"][0]["result"], "timed out");
    assert!(out["models"][0]["output"].is_string(), "{out:#}");
    assert!(start.elapsed().as_secs() < 10);
    assert!(out["next"].as_str().unwrap().contains("bounds smaller"));
}

/// What TLC's install and run cannot reach is a fault naming it, before any
/// TLC runs: no HOME, no curl, a source curl cannot read, a jar that is not
/// the pinned one, no java.
#[test]
#[cfg(unix)] // Uses a symlink and executable curl fixture.
fn tlc_installs_from_its_source_and_a_missing_home_curl_source_checksum_or_java_is_a_fault() {
    let dir = model_sample("model-reach", &[]);
    // The pinned TLC in this HOME, installed if it is not yet: a missing trace faults before TLC runs.
    let (code, out) = truefit_in(&dir, &["model", "--trace", "none.jsonl"]);
    assert_eq!(code, Some(2), "{out:#}");
    let pinned = PathBuf::from(std::env::var("HOME").unwrap())
        .join(".local/share/truefit/tlc/1.7.4/tla2tools.jar");
    let home = config("model-reach-home", "");
    let tlc = home.join(".local/share/truefit/tlc/1.7.4");
    let _ = std::fs::remove_dir_all(home.join(".local"));
    // A PATH with curl on it and nothing else.
    let bin = home.join("bin");
    let _ = std::fs::remove_dir_all(&bin);
    std::fs::create_dir_all(&bin).unwrap();
    let curl = Command::new("sh")
        .args(["-c", "command -v curl"])
        .output()
        .unwrap();
    std::os::unix::fs::symlink(
        String::from_utf8(curl.stdout).unwrap().trim(),
        bin.join("curl"),
    )
    .unwrap();
    // `from` None: no TRUEFIT_TLC_FROM, so the official release.
    let errors = |home: Option<&Path>, path: &Path, from: Option<&Path>| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_truefit"));
        c.arg("model").current_dir(&dir).env("PATH", path);
        match from {
            Some(f) => c.env("TRUEFIT_TLC_FROM", format!("file://{}", f.display())),
            None => c.env_remove("TRUEFIT_TLC_FROM"),
        };
        match home {
            Some(h) => c.env("HOME", h),
            None => c.env_remove("HOME"),
        };
        let out = c.output().unwrap();
        assert_eq!(out.status.code(), Some(2));
        let out: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert!(out["error"][0]["fix"].is_string(), "{out:#}");
        out["error"].clone()
    };
    let fault_from = |home: Option<&Path>, path: &Path, from: Option<&Path>| {
        let errors = errors(home, path, from);
        errors[0]["fault"].as_str().unwrap().to_string()
    };
    let fault = |home: Option<&Path>, path: &Path, from: &Path| fault_from(home, path, Some(from));
    let says = |fault: String, what: &str| assert!(fault.contains(what), "{fault}");
    says(fault(None, &bin, &pinned), "HOME is not set");
    says(
        fault(Some(&home), &home.join("none"), &pinned),
        "1.7.4 from file://",
    );
    says(fault(Some(&home), &home.join("none"), &pinned), ": curl: ");
    says(
        fault_from(Some(&home), &home.join("none"), None),
        "1.7.4 from https://github.com/tlaplus/tlaplus/releases/download/v1.7.4/tla2tools.jar: curl: ",
    );
    says(
        fault(Some(&home), &bin, &home.join("none.jar")),
        ": curl exit status",
    );
    // A transfer cut off midway (curl 18) is curl's failure, not a checksum's, and leaves no part.
    let cut = home.join("cut");
    std::fs::create_dir_all(&cut).unwrap();
    let partial = cut.join("curl");
    std::fs::write(&partial, "#!/bin/sh\nprintf partial > \"$5\"\nexit 18\n").unwrap();
    std::fs::set_permissions(
        &partial,
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    let fault_cut = fault(Some(&home), &cut, &pinned);
    assert!(
        fault_cut.ends_with(": curl exit status: 18") && !fault_cut.contains("SHA-256"),
        "{fault_cut}"
    );
    assert_eq!(std::fs::read_dir(&tlc).unwrap().count(), 0);
    // A jar whose checksum is not the pinned one is not installed.
    let bad = home.join("bad.jar");
    std::fs::write(&bad, "not TLC").unwrap();
    let fault_sum = fault(Some(&home), &bin, &bad);
    assert!(
        fault_sum.contains("its SHA-256 is") && fault_sum.contains("936a2620"),
        "{fault_sum}"
    );
    assert_eq!(std::fs::read_dir(&tlc).unwrap().count(), 0);
    // Installed from its source; then there is no java to run it on.
    let no_java = errors(Some(&home), &bin, Some(&pinned));
    assert_eq!(no_java.as_array().unwrap().len(), 1, "{no_java:#}");
    let said = no_java[0]["fault"].as_str().unwrap();
    assert!(said.starts_with("cannot run TLC (java): "), "{said}");
    assert_eq!(
        no_java[0]["fix"],
        "put a Java 11 or later `java` on PATH: TLC runs on it"
    );
    let installed: Vec<_> = std::fs::read_dir(&tlc)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(installed, ["tla2tools.jar"]);
    assert_eq!(
        std::fs::read(tlc.join("tla2tools.jar")).unwrap(),
        std::fs::read(&pinned).unwrap()
    );
}

/// A model is stale once its covered code changes after its commit: a
/// covered function's lines, not any line of its file; an entry without
/// `function` covers the whole file.
#[test]
fn next_gives_a_stale_model_once_its_covered_code_changes_after_its_commit() {
    let dir = model_sample("stale", &[]);
    let (code, out) = truefit_in(&dir, &["next"]);
    assert_eq!(code, Some(0));
    assert!(
        out["notes"][1].as_str().unwrap().contains("in no git repo"),
        "{out:#}"
    );
    let (one, toml) = confirmed(&dir, |t| t.to_string());
    let (_, out) = truefit_in(&dir, &["next", "--all"]);
    assert_eq!(but_promises(&out), serde_json::json!({}), "{out:#}");
    let awk = std::fs::read_to_string(dir.join("queue.awk")).unwrap();
    std::fs::write(dir.join("queue.awk"), awk.clone() + "# a change\n").unwrap();
    let (_, out) = truefit_in(&dir, &["next"]);
    let task = &out["task"];
    assert_eq!(task["kind"], "stale-model", "{out:#}");
    assert_eq!(
        task["summary"],
        format!("model queue: queue.awk changed since {one}")
    );
    // The two entries that name no function stand for the whole file;
    // applied_once's lines did not change.
    let covers = |out: &Value| out["task"]["evidence"]["changed"][0]["covers"].clone();
    assert_eq!(covers(&out).as_array().unwrap().len(), 2, "{out:#}");
    // Once they do, the file is still named whole in the summary.
    let inside = awk.replace("return 0", "return 0 # applied twice");
    std::fs::write(dir.join("queue.awk"), inside).unwrap();
    let (_, out) = truefit_in(&dir, &["next"]);
    assert_eq!(covers(&out).as_array().unwrap().len(), 3, "{out:#}");
    assert_eq!(
        out["task"]["summary"],
        format!("model queue: queue.awk changed since {one}")
    );
    assert_eq!(task["accept"], "truefit model queue");

    // Covering only functions, a change outside them is no task, a note.
    let only = |covers: &'static str| {
        move |t: &str| {
            let at = t.find("covers = [").unwrap();
            let end = at + t[at..].find("]\n").unwrap() + 2;
            format!("{}covers = [{covers}]\n{}", &t[..at], &t[end..])
        }
    };
    let functions = only(
        r#"{ action = "AppliedOnce", file = "queue.awk", function = "applied_once" }, { action = "Name", file = "queue.awk", function = "name, state" }"#,
    );
    std::fs::write(dir.join("truefit.toml"), functions(&toml)).unwrap();
    std::fs::write(dir.join("queue.awk"), awk.clone() + "# a change\n").unwrap();
    let (_, out) = truefit_in(&dir, &["next", "--all"]);
    assert_eq!(out["counts"].get("stale-model"), None, "{out:#}");
    let note = format!("model queue: queue.awk changed since {one} outside every covered function");
    assert!(
        out["notes"].as_array().unwrap().contains(&note.into()),
        "{out:#}"
    );
    // A line added inside applied_once, none removed.
    let inside = awk.replace(
        "if (applied[m] > 1) return 0",
        "if (applied[m] > 1) return 0\n  # each message once",
    );
    std::fs::write(dir.join("queue.awk"), inside).unwrap();
    let (_, out) = truefit_in(&dir, &["next"]);
    let task = &out["task"];
    assert_eq!(task["kind"], "stale-model", "{out:#}");
    assert_eq!(
        task["summary"],
        format!("model queue: queue.awk (applied_once) changed since {one}")
    );
    assert_eq!(
        task["evidence"]["changed"][0]["covers"],
        serde_json::json!([{"action": "AppliedOnce", "function": "applied_once", "changed": ["applied_once"]}])
    );
    // Without `function`, an entry covers its whole file.
    let whole = only(r#"{ action = "Step", file = "queue.awk" }"#);
    std::fs::write(dir.join("truefit.toml"), whole(&toml)).unwrap();
    std::fs::write(dir.join("queue.awk"), awk.clone() + "# a change\n").unwrap();
    let (_, out) = truefit_in(&dir, &["next"]);
    assert_eq!(out["task"]["kind"], "stale-model", "{out:#}");
    // So does one naming a function found at neither commit; once it is
    // added, its lines are a change of it.
    let later = only(r#"{ action = "Later", file = "queue.awk", function = "later" }"#);
    std::fs::write(dir.join("truefit.toml"), later(&toml)).unwrap();
    let (_, out) = truefit_in(&dir, &["next"]);
    let entry = |out: &Value| out["task"]["evidence"]["changed"][0]["covers"][0].clone();
    assert_eq!(out["task"]["kind"], "stale-model", "{out:#}");
    assert_eq!(entry(&out).get("changed"), None, "{out:#}");
    std::fs::write(
        dir.join("queue.awk"),
        awk + "function later() { return 1 }\n",
    )
    .unwrap();
    let (_, out) = truefit_in(&dir, &["next"]);
    assert_eq!(
        entry(&out)["changed"],
        serde_json::json!(["later"]),
        "{out:#}"
    );

    // A commit not in the repo's history is named.
    std::fs::write(dir.join("truefit.toml"), with_commit(&toml, "0000000")).unwrap();
    let (_, out) = truefit_in(&dir, &["next"]);
    assert!(
        out["task"]["summary"]
            .as_str()
            .unwrap()
            .contains("is not in this repo's history"),
        "{out:#}"
    );
}

/// `dir` made a git repo whose `truefit.toml`, edited by `edit`, confirms
/// its model at the first commit: that commit and the toml.
fn confirmed(dir: &Path, edit: impl Fn(&str) -> String) -> (String, String) {
    git_in(dir, &["init", "-q"]);
    git_in(dir, &["add", "."]);
    git_in(dir, &["commit", "-qm", "one"]);
    let one = git_in(dir, &["rev-parse", "HEAD"]);
    let toml = std::fs::read_to_string(dir.join("truefit.toml")).unwrap();
    let toml = with_commit(&edit(&toml), &one);
    std::fs::write(dir.join("truefit.toml"), &toml).unwrap();
    git_in(dir, &["commit", "-qam", "confirm the model at one"]);
    (one, toml)
}

fn git_in(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

/// `toml` with its model's `commit` set to `commit`.
fn with_commit(toml: &str, commit: &str) -> String {
    toml.lines()
        .map(|l| {
            if l.starts_with("commit = ") {
                format!("commit = \"{commit}\"")
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn model_faults_exit_2() {
    let covers = "commit = \"x\"\ncovers = [{ action = \"A\", file = \"f\", function = \"g\" }]\n";
    let model = |name: &str, extra: &str| {
        format!("[[model]]\nname = \"{name}\"\nspec = \"M.tla\"\nconfig = \"M.cfg\"\n{extra}")
    };
    let traced = config(
        "model-traced",
        &(model("a", covers)
            + "[model.trace]\nx = \"r.x\"\n"
            + &model("b", covers)
            + "[model.trace]\nx = \"r.x\"\n"),
    );
    std::fs::write(traced.join("t.jsonl"), "{\"step\":1}\n").unwrap();
    std::fs::write(traced.join("none.jsonl"), "{\"verdict\":\"pass\"}\n").unwrap();
    let plain = config("model-plain", &model("m", covers));
    for (dir, args, says) in [
        (&*config("model-none", ""), vec!["model"], "no [[model]]"),
        (
            &*config("model-uncovered", &model("m", "")),
            vec!["model"],
            "has no coverage record",
        ),
        (
            &*config("model-commit-only", &model("m", "commit = \"x\"\n")),
            vec!["model"],
            "has no coverage record",
        ),
        (
            &*config("model-twice", &(model("m", covers) + &model("m", covers))),
            vec!["model"],
            "declared twice",
        ),
        (
            &*config("model-zero", &model("m", &format!("{covers}limit = 0\n"))),
            vec!["model"],
            "limit of 0",
        ),
        (
            &*config("model-no-heap", &model("m", &format!("{covers}heap = 0\n"))),
            vec!["model"],
            "heap of 0 MB",
        ),
        (&*plain, vec!["model", "other"], "no model `other`"),
        (
            &*plain,
            vec!["model", "--trace", "t.jsonl"],
            "no model declares a [model.trace]",
        ),
        (&*plain, vec!["model", "m"], "is not found"),
        (&*plain, vec!["model", "--frob"], "not a model command"),
        (
            &*plain,
            vec!["model", "--frob", "--trace", "t.jsonl"],
            "not a model command",
        ),
        (
            &*plain,
            vec!["model", "m", "--trace"],
            "not a model command",
        ),
        (
            &*traced,
            vec!["model", "--trace", "t.jsonl"],
            "more than one model",
        ),
        (
            &*traced,
            vec!["model", "a", "--trace", "gone.jsonl"],
            "cannot read trace",
        ),
        (
            &*traced,
            vec!["model", "a", "--trace", "none.jsonl"],
            "holds no record",
        ),
    ] {
        let (code, out) = truefit_in(dir, &args);
        assert_eq!(code, Some(2), "{args:?}: {out:#}");
        let fault = out["error"][0]["fault"].as_str().unwrap();
        assert!(fault.contains(says), "{args:?}: {out:#}");
        assert!(out["error"][0]["fix"].is_string());
    }
}

/// Each sample promise's status, by name.
fn statuses(out: &Value) -> Vec<(&str, &str)> {
    let promises = out["promises"].as_array().unwrap();
    promises
        .iter()
        .map(|p| (p["name"].as_str().unwrap(), p["status"].as_str().unwrap()))
        .collect()
}

#[test]
fn promises_are_checked_and_reached_unreached_unchecked_or_kept() {
    let dir = sample("sim", "promise");
    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(1), "{out:#}");
    assert!(
        out["promises"][0]["why"]
            .as_str()
            .unwrap()
            .contains("no `truefit sim` run is recorded"),
        "{out:#}"
    );
    // Seeds that crash redeliver a message: their steps check applied-once.
    let (_, sim) = truefit_in(&dir, &["sim", "--seeds", "20"]);
    assert!(
        sim["reached"]["applied-once"]["seeds"].as_u64().unwrap() > 0,
        "{sim:#}"
    );
    // Reached by the model, but not backed until `truefit model` records its traces.
    let (_, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(out["promises"][0]["status"], "unbacked", "{out:#}");
    assert!(
        out["promises"][0]["why"]
            .as_str()
            .unwrap()
            .contains("no `truefit model queue` run is recorded"),
        "{out:#}"
    );
    let (_, next) = truefit_in(&dir, &["next", "--all"]);
    let task = next["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["kind"] == "unbacked-model")
        .unwrap();
    assert_eq!(task["evidence"]["promises"][0]["promise"], "applied-once");
    assert_eq!(task["summary"], "model queue does not back applied-once");
    let (code, out) = answer(
        Command::new(env!("CARGO_BIN_EXE_truefit"))
            .arg("model")
            .current_dir(&dir)
            .env("PATH", stand_in_java(&dir, SAMPLE_TLC)),
    );
    assert_eq!(code, Some(0), "{out:#}");
    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(1));
    assert!(
        !out["next"].as_str().unwrap().contains("unbacked"),
        "{out:#}"
    );
    let want = [
        ("applied-once", "checked"),
        ("no-lost-message", "unreached"),
        ("head-in-range", "unchecked"),
        ("seeded", "kept"),
    ];
    assert_eq!(statuses(&out), want, "{out:#}");
    let why = out["promises"][1]["why"].as_str().unwrap();
    assert!(
        why.contains("no step of the last `truefit sim` (20 seeds"),
        "{why}"
    );
    assert!(
        why.contains("Queue.cfg checks no invariant named `no-lost-message`"),
        "{why}"
    );

    // The one candidate no promise registers is asked, then not again once marked.
    let unmarked = out["candidates"]["unmarked"].as_array().unwrap();
    assert_eq!(out["candidates"]["found"], 5);
    assert_eq!(unmarked.len(), 1, "{out:#}");
    assert_eq!(unmarked[0]["source"], "SPEC.md:11");
    let hash = unmarked[0]["hash"].as_str().unwrap().to_string();
    let (_, next) = truefit_in(&dir, &["next", "--all"]);
    let kinds = serde_json::json!({"unregistered-promise": 1, "unreached-promise": 1, "unchecked-promise": 1});
    let mut counts = next["counts"].clone();
    counts.as_object_mut().unwrap().remove("failing-seed");
    assert_eq!(counts, kinds, "{next:#}");
    let tasks = next["tasks"].as_array().unwrap();
    let task = tasks
        .iter()
        .find(|t| t["kind"] == "unregistered-promise")
        .unwrap();
    assert_eq!(task["accept"], "truefit promise");
    assert_eq!(task["evidence"]["unmarked"][0]["hash"], hash.as_str());
    let (code, out) = truefit_in(&dir, &["promise", "--mark", &hash, "maybe"]);
    assert_eq!(code, Some(2), "{out:#}");
    let (code, out) = truefit_in(&dir, &["promise", "--mark", "0000", "not"]);
    assert_eq!(code, Some(2), "{out:#}");
    assert!(
        out["error"][0]["fault"]
            .as_str()
            .unwrap()
            .contains("no candidate's hash")
    );
    // A mark is a hash and its mark: one without the other is refused before any is read.
    for marks in [&[][..], &[hash.as_str()]] {
        let (code, out) = truefit_in(&dir, &[&["promise", "--mark"][..], marks].concat());
        assert_eq!(code, Some(2), "{out:#}");
        assert!(
            out["error"][0]["fault"]
                .as_str()
                .unwrap()
                .contains("is not a promise command"),
            "{out:#}"
        );
    }
    let (_, out) = truefit_in(
        &dir,
        &["promise", "--mark", &hash, "not", "--why", "a description"],
    );
    let mark = std::fs::read_to_string(dir.join(format!(".truefit/marks/{hash}.json"))).unwrap();
    let mark: Value = serde_json::from_str(&mark).unwrap();
    assert_eq!(mark["why"], "a description", "{mark:#}");
    assert_eq!(
        out["candidates"]["unmarked"],
        serde_json::json!([]),
        "{out:#}"
    );
    let (_, next) = truefit_in(&dir, &["next", "--all"]);
    assert!(
        next["counts"].get("unregistered-promise").is_none(),
        "{next:#}"
    );

    // A sentence that changed is asked again; one marked a promise waits to be registered.
    let spec = std::fs::read_to_string(dir.join("SPEC.md")).unwrap();
    std::fs::write(dir.join("SPEC.md"), spec.replace("in awk", "in awk alone")).unwrap();
    let (_, out) = truefit_in(&dir, &["promise"]);
    let again = out["candidates"]["unmarked"][0]["hash"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(again, hash);
    let (_, out) = truefit_in(&dir, &["promise", "--mark", &again, "promise"]);
    assert_eq!(
        out["candidates"]["unregistered"][0]["hash"],
        again.as_str(),
        "{out:#}"
    );

    // A sim run fresh_days old is fresh; one older reaches nothing.
    let toml = std::fs::read_to_string(dir.join("truefit.toml")).unwrap();
    std::fs::write(
        dir.join("truefit.toml"),
        format!("[contract]\nfresh_days = 0\n{toml}"),
    )
    .unwrap();
    let (_, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(out["promises"][0]["status"], "checked", "{out:#}");
    let reached = dir.join(".truefit/sim.reached.json");
    let old = std::fs::read_to_string(&reached).unwrap();
    let date = serde_json::from_str::<Value>(&old).unwrap()["date"]
        .as_str()
        .unwrap()
        .to_string();
    std::fs::write(&reached, old.replace(&date, "2000-01-01")).unwrap();
    let (_, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(out["promises"][0]["status"], "unreached");
    assert!(
        out["promises"][0]["why"]
            .as_str()
            .unwrap()
            .contains("over fresh_days"),
        "{out:#}"
    );
}

#[test]
fn a_promise_of_what_runs_at_once_needs_sim_and_model_or_a_reason() {
    let promise = |extra: &str| {
        format!(
            "[promises]\nsources = []\n[[promise]]\nname = \"redelivered\"\nsays = \"A message lost in a crash is delivered again.\"\nsource = \"SPEC.md:1\"\ncheck = [\"test\"]\n{extra}"
        )
    };
    let dir = config("promise-concurrent", &promise(""));
    let _ = std::fs::remove_dir_all(dir.join(".git"));
    // Registered today: its `why` is within its grace.
    commit_on(&dir, &utc_day(0));
    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(1), "{out:#}");
    assert_eq!(out["promises"][0]["status"], "unchecked");
    assert!(
        out["promises"][0]["why"]
            .as_str()
            .unwrap()
            .contains("needs both `sim` and `model`")
    );
    let (_, next) = truefit_in(&dir, &["next"]);
    assert_eq!(next["task"]["kind"], "unchecked-promise", "{next:#}");
    std::fs::write(
        dir.join("truefit.toml"),
        promise("why = \"its test drives every crash point\""),
    )
    .unwrap();
    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(
        (code, &out["promises"][0]["status"]),
        (Some(0), &"unnamed".into()),
        "{out:#}"
    );
    // Said so where its words do not tell.
    let plain =
        promise("concurrent = true").replace("lost in a crash is delivered again", "is applied");
    std::fs::write(dir.join("truefit.toml"), plain).unwrap();
    let (code, _) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(1));
    // One of the two it needs is not enough.
    let sim_only = promise("").replace("check = [\"test\"]", "check = [\"sim\"]");
    std::fs::write(dir.join("truefit.toml"), sim_only).unwrap();
    let (_, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(out["promises"][0]["status"], "unchecked", "{out:#}");
}

#[test]
fn a_test_check_names_its_tests_and_truefit_finds_them_in_the_suites_listing() {
    let promise = |name: &str, check: &str| {
        format!(
            "[[promise]]\nname = \"{name}\"\nsays = \"It never {name}.\"\nsource = \"SPEC.md:1\"\ncheck = [\"{check}\"]\n"
        )
    };
    let listed = promise("listed", "test kept_once, raises it, last, test_two");
    let renamed = promise("renamed", "test kept_twice");
    let partly = promise("partly", "test once");
    let (bare, bare_too) = (promise("bare", "test"), promise("bare-too", "test"));
    let head = "[promises]\nsources = []\ntests = \"sh ./list-tests --list\"\n";
    let dir = config(
        "promise-tests",
        &format!("{head}{listed}{renamed}{partly}{bare}{bare_too}"),
    );
    // cargo's listing (`<path>::<name>: test`), swift's (`<Suite>/<name>`) and a count line.
    std::fs::write(
        dir.join("list-tests"),
        "[ \"$1\" = --list ] || exit 3\nprintf 'cli::kept_once: test\\nSuite.Case/test_two\\nraises it, last\\n2 tests, 0 benchmarks\\n'\n",
    )
    .unwrap();
    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(1), "{out:#}");
    assert_eq!(
        statuses(&out),
        [
            ("listed", "checked"),
            ("renamed", "unchecked"),
            ("partly", "unchecked"),
            ("bare", "unnamed"),
            ("bare-too", "unnamed"),
        ],
        "{out:#}"
    );
    assert!(
        out["promises"][1]["why"]
            .as_str()
            .unwrap()
            .contains("`kept_twice`"),
        "{out:#}"
    );
    let (_, next) = truefit_in(&dir, &["next", "--all"]);
    assert_eq!(next["counts"]["unchecked-promise"], 2, "{next:#}");
    // Bare `test` checks are named in one task, and do not fail the exit.
    std::fs::write(
        dir.join("truefit.toml"),
        format!("{head}{listed}{bare}{bare_too}"),
    )
    .unwrap();
    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(0), "{out:#}");
    assert!(out["next"].as_str().unwrap().contains("unnamed"), "{out:#}");
    let (_, next) = truefit_in(&dir, &["next", "--all"]);
    assert_eq!(
        next["counts"],
        serde_json::json!({"name-tests": 1}),
        "{next:#}"
    );
    let task = &next["tasks"][0];
    let named: Vec<&str> = task["evidence"]["promises"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(named, ["bare", "bare-too"], "{task:#}");
    assert_eq!(task["accept"], "truefit promise");
    // Once each is named, nothing asks for names.
    std::fs::write(dir.join("truefit.toml"), format!("{head}{listed}")).unwrap();
    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(0), "{out:#}");
    assert!(
        !out["next"].as_str().unwrap().contains("unnamed"),
        "{out:#}"
    );
    // The listing runs only when a promise names a test.
    let broken = "[promises]\nsources = []\ntests = \"exit 1\"\n";
    std::fs::write(dir.join("truefit.toml"), format!("{broken}{bare}")).unwrap();
    assert_eq!(truefit_in(&dir, &["promise"]).0, Some(0));
    // Without a listing, a named test cannot be seen.
    std::fs::write(
        dir.join("truefit.toml"),
        format!("[promises]\nsources = []\n{listed}"),
    )
    .unwrap();
    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(
        (code, &out["promises"][0]["status"]),
        (Some(1), &"unchecked".into()),
        "{out:#}"
    );
    assert!(
        out["promises"][0]["why"]
            .as_str()
            .unwrap()
            .contains("[promises] tests"),
        "{out:#}"
    );
    // A listing that fails, or runs past its bound, is a fault; one that
    // fails says its exit code and the end of its stderr.
    for (tests, says) in [
        ("sh ./list-tests", "`sh ./list-tests` exited 3"),
        (
            "echo build broke >&2; exit 3",
            "exited 3; its stderr ends:\nbuild broke",
        ),
        ("sleep 5", "timed out after 1 s"),
    ] {
        std::fs::write(
            dir.join("truefit.toml"),
            format!("[promises]\nsources = []\ntests = \"{tests}\"\ntests_limit = 1\n{listed}"),
        )
        .unwrap();
        for command in ["promise", "next", "check"] {
            let (code, out) = truefit_in(&dir, &[command]);
            assert_eq!(code, Some(2), "{out:#}");
            assert!(
                out["error"][0]["fault"].as_str().unwrap().contains(says),
                "{out:#}"
            );
        }
    }
    // An empty name is no name.
    std::fs::write(
        dir.join("truefit.toml"),
        format!("{head}{}", promise("empty", "test a,,b")),
    )
    .unwrap();
    assert_eq!(truefit_in(&dir, &["promise"]).0, Some(2));
}

#[test]
fn chinese_and_japanese_promises_are_candidates_with_their_rungs_and_stable_hashes() {
    let dir = config("promise-cjk", "[promises]\nsources = [\"SPEC.md\"]\n");
    std::fs::write(
        dir.join("SPEC.md"),
        "# 规格\n\n这是一张照片。索引仅在空闲时执行。\n崩溃重启后，任务不会丢失！\n\n- 結果は必ず保存される。再試行しても一度だけ適用される。\n",
    )
    .unwrap();
    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(1), "{out:#}");
    let found: Vec<(&str, &str, &str)> = out["candidates"]["unmarked"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["source"].as_str().unwrap(),
                c["sentence"].as_str().unwrap(),
                c["rung"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        found,
        vec![
            ("SPEC.md:3", "索引仅在空闲时执行。", "test"),
            ("SPEC.md:4", "崩溃重启后，任务不会丢失！", "sim and model"),
            ("SPEC.md:6", "結果は必ず保存される。", "test"),
            (
                "SPEC.md:6",
                "再試行しても一度だけ適用される。",
                "sim and model"
            ),
        ],
        "{out:#}"
    );
    let (_, again) = truefit_in(&dir, &["promise"]);
    assert_eq!(again["candidates"], out["candidates"]);
    let hash = out["candidates"]["unmarked"][0]["hash"].as_str().unwrap();
    let (_, marked) = truefit_in(&dir, &["promise", "--mark", hash, "not"]);
    assert_eq!(
        marked["candidates"]["unmarked"].as_array().unwrap().len(),
        3
    );
}

#[test]
fn a_candidate_marked_a_promise_fails_until_registered_and_readmes_are_read_by_default() {
    let toml = "[[standin]]\nname = \"git\"\nrun = [\"true\"]\nreal = [\"true\"]\nfaults = [\"gone\"]\n[[standin.case]]\nname = \"c\"\nfault = \"gone\"\n";
    let dir = config("promise-default", toml);
    std::fs::write(dir.join("README.md"), "A ref is never moved backwards.\n").unwrap();
    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(1), "{out:#}");
    let hash = out["candidates"]["unmarked"][0]["hash"]
        .as_str()
        .unwrap()
        .to_string();
    let (code, out) = truefit_in(&dir, &["promise", "--mark", &hash, "promise"]);
    assert_eq!(code, Some(1), "{out:#}");
    assert_eq!(
        out["candidates"]["unregistered"][0]["source"],
        "README.md:1"
    );
    let registered = format!(
        "{toml}[[promise]]\nname = \"no-rewind\"\nsays = \"A ref is never moved backwards.\"\nsource = \"README.md:1\"\ncheck = [\"contract git\"]\n"
    );
    std::fs::write(dir.join("truefit.toml"), registered).unwrap();
    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(0), "{out:#}");
    assert_eq!(out["promises"][0]["status"], "checked");
}

#[test]
fn promise_faults_exit_2() {
    let dir = config(
        "promise-faults",
        "[[promise]]\nname = \"a\"\nsays = \"s\"\nsource = \"f:1\"\ncheck = [\"model nope\", \"contract x\", \"frob\", \"sim now\"]\n\
         [[promise]]\nname = \"a\"\nsays = \"s\"\nsource = \"f:1\"\ncheck = [\"test\"]\nkept = \"k\"\n",
    );
    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(2), "{out:#}");
    assert_eq!(out["error"].as_array().unwrap().len(), 6, "{out:#}");
    let (code, _) = truefit_in(&dir, &["promise", "--frob"]);
    assert_eq!(code, Some(2));
}

#[test]
fn a_file_fixed_twice_is_owed_a_promise_until_a_check_covers_it_or_it_is_marked_not() {
    let dir = sample("history", "fixed-often");
    let (_, out) = truefit_in(&dir, &["next", "--all"]);
    assert!(
        out["notes"]
            .to_string()
            .contains("files fixed often are not looked for"),
        "{out:#}"
    );
    assert!(
        Command::new("sh")
            .arg(dir.join("history"))
            .status()
            .unwrap()
            .success()
    );
    let (code, out) = truefit_in(&dir, &["next", "--all"]);
    assert_eq!(code, Some(0));
    // truefit.toml and the model's spec, changed by the same fixes, are no
    // code; truefit's own task (fixture#3), whose title says lost, is no fix.
    assert_eq!(
        out["counts"],
        serde_json::json!({"fixed-often": 1}),
        "{out:#}"
    );
    let task = out["tasks"][0].clone();
    let base = std::fs::read_to_string(dir.join("truefit.toml")).unwrap();
    // Two fixes are not fixed often by default; and where no check can cover
    // a file (no [[model]], no [sim]), the files are a note, not a task:
    // ledger.awk, and models/Ledger.tla, now no model's spec.
    let model = base.find("[[model]]").unwrap();
    for (toml, note) in [
        (base.replace("fixed_often = 2", ""), false),
        (base[..model].to_string(), true),
        (base[..model].replace("fixed_often = 2", ""), false),
    ] {
        std::fs::write(dir.join("truefit.toml"), &toml).unwrap();
        let (_, out) = truefit_in(&dir, &["next", "--all"]);
        assert_eq!(out["counts"].get("fixed-often"), None, "{toml}: {out:#}");
        let said = out["notes"].to_string().contains(
            "2 files were changed by 2 or more fixes in 180 days, and no check here can cover a file",
        );
        assert_eq!(said, note, "{toml}: {out:#}");
    }
    std::fs::write(
        dir.join("truefit.toml"),
        base.replace("fixed_often = 2", "fixed_often = 0"),
    )
    .unwrap();
    let (code, out) = truefit_in(&dir, &["next", "--all"]);
    assert_eq!(code, Some(2), "{out:#}");
    assert!(
        out["error"][0]["fix"]
            .as_str()
            .unwrap()
            .contains("1 or more"),
        "{out:#}"
    );
    std::fs::write(dir.join("truefit.toml"), &base).unwrap();
    assert_eq!(
        task["summary"],
        "ledger.awk was changed by 2 fixes in 180 days, and no registered promise's check covers it"
    );
    let fixes: Vec<&str> = task["evidence"]["commits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["fix"].as_str().unwrap())
        .collect();
    assert_eq!(fixes[0], "fixture#2", "{task:#}");
    assert_eq!(
        fixes[1].len(),
        40,
        "a fix naming no issue is its own commit: {task:#}"
    );
    let hash = task["evidence"]["hash"].as_str().unwrap().to_string();
    for args in [
        &["not"][..],
        &["not", "--why", " "],
        &["promise", "--why", "x"],
    ] {
        let mut mark = vec!["promise", "--mark", &hash];
        mark.extend(args);
        let (code, out) = truefit_in(&dir, &mark);
        assert_eq!(code, Some(2), "{args:?}: {out:#}");
        let fault = out["error"][0]["fault"].as_str().unwrap();
        assert!(
            fault.contains("marked only `not` with its `--why`"),
            "{fault}"
        );
    }
    let (code, _) = truefit_in(
        &dir,
        &[
            "promise",
            "--mark",
            &hash,
            "not",
            "--why",
            "two slips, no promise",
        ],
    );
    assert_eq!(code, Some(0));
    let mark = std::fs::read_to_string(dir.join(format!(".truefit/marks/{hash}.json"))).unwrap();
    assert!(mark.contains("two slips, no promise"), "{mark}");
    let (_, out) = truefit_in(&dir, &["next"]);
    assert_eq!(out["task"], Value::Null, "{out:#}");
    // A commit that is no fix asks nothing; a new fix asks again; a promise
    // whose check covers it answers.
    std::fs::write(dir.join("ledger.awk"), "{ charged[$1] += $2 }\n").unwrap();
    let git = |args: &[&str]| {
        let ok = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(&dir)
            .status()
            .unwrap();
        assert!(ok.success());
    };
    git(&["commit", "-qam", "Simpler"]);
    let (_, out) = truefit_in(&dir, &["next"]);
    assert_eq!(out["task"], Value::Null, "{out:#}");
    std::fs::write(dir.join("ledger.awk"), "{ charged[$1] += $2 + 0 }\n").unwrap();
    git(&["commit", "-qam", "Fix a blank amount"]);
    let (_, out) = truefit_in(&dir, &["next"]);
    assert_eq!(out["task"]["kind"], "fixed-often", "{out:#}");
    assert_ne!(out["task"]["evidence"]["hash"], hash.as_str());
    let promise = |check: &str| {
        format!(
            "\n[[promise]]\nname = \"charged-once\"\nsays = \"An order is charged once.\"\nsource = \"README.md:1\"\ncheck = [\"{check}\"]\n"
        )
    };
    for toml in [
        "[sim]\nrun = [\"./sim\"]\ncode = [\"*.awk\"]\n".to_string() + &promise("sim"),
        // A model's `covers` naming the file answers as the simulation's code does.
        "[[model]]\nname = \"ledger-code\"\nspec = \"L.tla\"\nconfig = \"L.cfg\"\ncommit = \"x\"\ncovers = [{ action = \"Charge\", file = \"ledger.awk\", function = \"main\" }]\n".to_string()
            + &promise("model ledger-code"),
    ] {
        std::fs::write(dir.join("truefit.toml"), base.clone() + &toml).unwrap();
        let (_, out) = truefit_in(&dir, &["next", "--all"]);
        assert_eq!(out["counts"].get("fixed-often"), None, "{toml}: {out:#}");
    }
}

#[test]
fn a_failing_seed_whose_invariant_no_promise_names_is_owed_one() {
    let dir = sample("sim", "seed-promise");
    let (code, _) = truefit_in(&dir, &["sim", "--seeds", "10"]);
    assert_eq!(code, Some(1));
    let (_, out) = truefit_in(&dir, &["next", "--all"]);
    assert_eq!(
        out["counts"].get("failing-seed-promise"),
        None,
        "applied-once is registered: {out:#}"
    );
    let toml = std::fs::read_to_string(dir.join("truefit.toml")).unwrap();
    std::fs::write(
        dir.join("truefit.toml"),
        toml.replace("name = \"applied-once\"", "name = \"applied-at-most-once\""),
    )
    .unwrap();
    let (_, out) = truefit_in(&dir, &["next", "--all"]);
    assert_eq!(out["counts"]["failing-seed-promise"], 1, "{out:#}");
    let task = out["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["kind"] == "failing-seed-promise")
        .unwrap();
    assert_eq!(task["evidence"]["invariant"], "applied-once");
    assert_eq!(
        task["evidence"]["seeds"].as_array().unwrap().len(),
        kept_seeds(&dir).len()
    );
    let hash = task["evidence"]["hash"].as_str().unwrap();
    let (code, _) = truefit_in(
        &dir,
        &[
            "promise",
            "--mark",
            hash,
            "not",
            "--why",
            "the sample's own check",
        ],
    );
    assert_eq!(
        code,
        Some(1),
        "marked; the renamed promise is still unreached"
    );
    let (_, out) = truefit_in(&dir, &["next", "--all"]);
    assert_eq!(out["counts"].get("failing-seed-promise"), None, "{out:#}");
}

#[test]
fn a_promise_kept_by_a_contract_whose_stand_in_declares_no_fault_is_unreached() {
    let dir = config(
        "promise-no-fault",
        r#"[promises]
sources = []
[[promise]]
name = "saved"
says = "A token issued is never dropped."
source = "SPEC.md:1"
check = ["contract e"]
[[standin]]
name = "e"
run = ["/bin/echo"]
real = ["echo"]
[[standin.case]]
name = "c"
"#,
    );
    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(1), "{out:#}");
    assert_eq!(statuses(&out), [("saved", "unreached")]);
    let why = out["promises"][0]["why"].as_str().unwrap();
    assert!(why.contains("stand-in e: it declares no fault"), "{why}");
    let toml = std::fs::read_to_string(dir.join("truefit.toml")).unwrap();
    let with_fault = toml.replace(
        "real = [\"echo\"]\n",
        "real = [\"echo\"]\nfaults = [\"gone\"]\n",
    ) + "fault = \"gone\"\n";
    std::fs::write(dir.join("truefit.toml"), with_fault).unwrap();
    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(statuses(&out), [("saved", "checked")], "{out:#}");
    assert_eq!(code, Some(0), "{out:#}");
}

/// One promise, `kept` with its reason, and `end`.
fn kept(end: &str) -> String {
    format!(
        "[promises]\nsources = []\n[[promise]]\nname = \"offline\"\nsays = \"No photo is ever uploaded.\"\nsource = \"SPEC.md:5\"\nkept = \"not built yet: phase 3 adds the test\"\n{end}"
    )
}

fn why(out: &Value) -> &str {
    out["promises"][0]["why"].as_str().unwrap_or("")
}

#[test]
fn a_kept_promise_whose_date_passes_is_unchecked_and_next_asks_for_its_check() {
    let dir = config("kept-until", &kept("kept_until = \"2999-01-01\"\n"));
    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(0), "{out:#}");
    assert_eq!(out["promises"][0]["status"], "kept");
    assert_eq!(out["promises"][0]["until"], "2999-01-01", "{out:#}");
    // Kept on its day, unchecked the day after.
    let today = utc_day(0);
    std::fs::write(
        dir.join("truefit.toml"),
        kept(&format!("kept_until = \"{today}\"\n")),
    )
    .unwrap();
    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(0), "{out:#}");
    std::fs::write(
        dir.join("truefit.toml"),
        kept("kept_until = \"2000-01-01\"\n"),
    )
    .unwrap();
    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(1), "{out:#}");
    assert_eq!(out["promises"][0]["status"], "unchecked");
    assert!(
        why(&out).contains("kept until 2000-01-01, which has passed"),
        "{out:#}"
    );
    assert!(
        why(&out).contains("not built yet: phase 3 adds the test"),
        "{out:#}"
    );
    let (_, next) = truefit_in(&dir, &["next"]);
    assert_eq!(next["task"]["kind"], "unchecked-promise", "{next:#}");
    assert!(
        next["task"]["summary"]
            .as_str()
            .unwrap()
            .starts_with("give offline its check: "),
        "{next:#}"
    );
}

#[test]
fn a_kept_promise_is_unchecked_once_a_path_it_waits_for_appears() {
    let dir = config(
        "kept-absent",
        &kept("kept_while_absent = [\"App/**/*.swift\"]\n"),
    );
    std::fs::create_dir_all(dir.join("App/RollMind/People")).unwrap();
    std::fs::write(dir.join("App/README.md"), "").unwrap();
    std::fs::create_dir_all(dir.join("App/.build")).unwrap();
    std::fs::write(dir.join("App/.build/Gen.swift"), "").unwrap();
    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(0), "{out:#}");
    assert_eq!(out["promises"][0]["status"], "kept");
    std::fs::write(dir.join("App/RollMind/People/Album.swift"), "").unwrap();
    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(1), "{out:#}");
    assert_eq!(out["promises"][0]["status"], "unchecked");
    assert!(
        why(&out).contains("App/RollMind/People/Album.swift exists (`App/**/*.swift`)"),
        "{out:#}"
    );
    // `**` is also no directory at all.
    std::fs::remove_dir_all(dir.join("App/RollMind")).unwrap();
    let (code, _) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(0));
    std::fs::write(dir.join("App/Main.swift"), "").unwrap();
    let (code, _) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(1));
}

#[test]
fn a_kept_promise_is_unchecked_once_its_issue_closes_and_kept_while_it_cannot_be_read() {
    let toml = kept("kept_until_issue = \"org/fixture#80\"\n");
    let dir = config("kept-issue", &toml);
    let run = |path: &str| {
        answer(
            Command::new(env!("CARGO_BIN_EXE_truefit"))
                .arg("promise")
                .current_dir(&dir)
                .env("PATH", path),
        )
    };
    let (code, out) = run("");
    assert_eq!(code, Some(0), "{out:#}");
    assert!(
        out["promises"][0]["note"]
            .as_str()
            .unwrap_or("")
            .contains("gh cannot run here: whether org/fixture#80 is closed is not read"),
        "{out:#}"
    );
    let fake = dir.join("gh");
    std::fs::write(
        &fake,
        r#"#!/bin/sh
echo "$*" >called
[ "$*" = "issue view 80 --repo org/fixture --json state" ] || exit 3
case "$(cat state)" in
    error) echo '{"state":"CLOSED"}'; exit 1 ;;
    malformed) echo bad ;;
    *) printf '{"state":"%s"}\n' "$(cat state)" ;;
esac
"#,
    )
    .unwrap();
    Command::new("chmod").arg("+x").arg(&fake).status().unwrap();
    let run = || run(&format!("{}:/usr/bin:/bin", dir.display()));
    let both = toml.replace("[promises]", "[promises]\ntests = 'echo retry'")
        + &cheaper("retry", "why_until = \"org/fixture#80\"\n");
    let file = dir.join("truefit.toml");
    std::fs::write(&file, &both).unwrap();
    for state in ["OPEN", "error", "malformed", "UNKNOWN"] {
        std::fs::write(dir.join("state"), state).unwrap();
        let (code, out) = run();
        assert_eq!(code, Some(0), "{state}: {out:#}");
        assert_eq!(statuses(&out), [("offline", "kept"), ("retry", "checked")]);
        for p in out["promises"].as_array().unwrap() {
            let note = "returned no usable state: whether org/fixture#80 is closed is not read";
            if state == "OPEN" {
                assert!(p["note"].is_null(), "{out:#}");
            } else {
                assert!(p["note"].as_str().unwrap().contains(note), "{out:#}");
            }
        }
    }
    std::fs::write(dir.join("state"), "CLOSED").unwrap();
    let expired = |reason: &str| {
        let (code, out) = run();
        assert_eq!(code, Some(1), "{out:#}");
        assert_eq!(out["promises"].as_array().unwrap().len(), 2, "{out:#}");
        for p in out["promises"].as_array().unwrap() {
            assert_eq!(p["status"], "unchecked", "{out:#}");
            assert!(p["why"].as_str().unwrap().contains(reason), "{out:#}");
        }
    };
    expired("org/fixture#80 is closed");
    // Legacy numbers belong to a different tracker. Never guess a GitHub repo.
    std::fs::remove_file(dir.join("called")).unwrap();
    std::fs::write(file, both.replace("org/fixture", "fixture")).unwrap();
    expired("fixture#80 names a retired tracker issue");
    assert!(!dir.join("called").exists());
}

/// The UTC date `ago` days before today (after it, when negative), as YYYY-MM-DD.
fn utc_day(ago: i32) -> String {
    let out = Command::new("date")
        .args(["-u", &format!("-v{:+}d", -ago), "+%F"])
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

/// Makes `dir` a git repo whose one commit, of all its files, is dated `date` (YYYY-MM-DD).
fn commit_on(dir: &Path, date: &str) {
    let at = format!("{date}T12:00:00Z");
    for args in [
        &["init", "-q"][..],
        &["add", "."],
        &["commit", "-qm", "promises"],
    ] {
        let ok = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_DATE", &at)
            .env("GIT_COMMITTER_DATE", &at)
            .status()
            .unwrap();
        assert!(ok.success());
    }
}

#[test]
fn a_bare_kept_is_warned_for_14_days_after_its_line_changed_then_unchecked() {
    // Changed today: kept, warned, with the end to give it.
    let dir = config("kept-bare-new", &kept(""));
    let _ = std::fs::remove_dir_all(dir.join(".git"));
    commit_on(&dir, &utc_day(0));
    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(0), "{out:#}");
    let p = &out["promises"][0];
    assert_eq!(p["status"], "kept", "{out:#}");
    assert!(
        p["warning"].as_str().unwrap_or("").contains("no end"),
        "{out:#}"
    );
    assert!(
        p["suggest"]
            .as_str()
            .unwrap_or("")
            .starts_with("kept_until = \""),
        "{out:#}"
    );
    assert!(
        out["next"].as_str().unwrap().contains("`suggest`"),
        "{out:#}"
    );

    // Changed long ago: past the grace, unchecked, still with its suggestion.
    let dir = config("kept-bare-old", &kept(""));
    let _ = std::fs::remove_dir_all(dir.join(".git"));
    commit_on(&dir, "2000-01-01");
    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(1), "{out:#}");
    let p = &out["promises"][0];
    assert_eq!(p["status"], "unchecked", "{out:#}");
    assert!(why(&out).contains("last changed on 2000-01-01"), "{out:#}");
    assert!(
        why(&out).contains("not built yet: phase 3 adds the test"),
        "{out:#}"
    );
    // Past its grace, the end it suggests is counted from today.
    assert_eq!(
        p["suggest"],
        format!("kept_until = \"{}\"", utc_day(-14)),
        "{out:#}"
    );

    // The grace's last day is kept; the day after is not.
    for (ago, code) in [(14, Some(0)), (15, Some(1))] {
        let dir = config(&format!("kept-bare-{ago}"), &kept(""));
        let _ = std::fs::remove_dir_all(dir.join(".git"));
        commit_on(&dir, &utc_day(ago));
        let (got, out) = truefit_in(&dir, &["promise"]);
        assert_eq!(got, code, "{ago} days ago: {out:#}");
    }

    // Kept forever, with its reason: no end is asked.
    std::fs::write(dir.join("truefit.toml"), kept("kept_forever = true\n")).unwrap();
    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(0), "{out:#}");
    assert!(out["promises"][0]["warning"].is_null(), "{out:#}");

    // No history dates its line: there is no grace to count.
    let dir = config("kept-bare-nogit", &kept(""));
    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(1), "{out:#}");
    assert!(why(&out).contains("no git history dates"), "{out:#}");
}

#[test]
fn a_kept_end_is_declared_rightly_or_exits_2() {
    let promise =
        |lines: &str| format!("[[promise]]\nname = \"p\"\nsays = \"s\"\nsource = \"f:1\"\n{lines}");
    for (bad, said) in [
        (
            "kept_until = \"2026-12-01\"\ncheck = [\"test\"]\n",
            "an end of `kept`",
        ),
        ("kept = \"k\"\nkept_until = \"soon\"\n", "is no date"),
        ("kept = \"k\"\nkept_until_issue = \"80\"\n", "is no issue"),
        (
            "kept = \"k\"\nkept_until_issue = \"fixture#x\"\n",
            "is no issue",
        ),
        (
            "kept = \"k\"\nkept_until_issue = \"org/repo/fixture#80\"\n",
            "is no issue",
        ),
        ("kept_while_absent = [\"App\"]\n", "an end of `kept`"),
        ("kept_until_issue = \"fixture#80\"\n", "an end of `kept`"),
        (
            "kept = \"k\"\nkept_forever = true\nkept_while_absent = [\"App\"]\n",
            "both",
        ),
        (
            "kept = \"k\"\nkept_while_absent = [\"\"]\n",
            "an empty path",
        ),
        (
            "kept = \"k\"\nkept_forever = true\nkept_until = \"2999-01-01\"\n",
            "both",
        ),
        (
            "kept = \" \"\nkept_forever = true\n",
            "why no check can exist",
        ),
    ] {
        let dir = config("kept-faults", &promise(bad));
        let (code, out) = truefit_in(&dir, &["promise"]);
        assert_eq!(code, Some(2), "{bad}: {out:#}");
        assert!(
            out["error"][0]["fault"]
                .as_str()
                .unwrap_or("")
                .contains(said),
            "{bad}: {out:#}"
        );
    }
}

#[test]
fn a_stand_in_behind_a_wrapper_is_the_run_word_under_standins() {
    let dir = config(
        "wrapped",
        r#"[contract]
standins = ["tests/fake-*"]
[[standin]]
name = "x"
run = ["tests/wrap", "tests/fake-x"]
real = ["tests/wrap", "echo"]
[[standin.case]]
name = "c"
args = ["hi"]
"#,
    );
    std::fs::create_dir_all(dir.join("tests")).unwrap();
    let script = |name: &str, body: &str| {
        let path = dir.join("tests").join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        Command::new("chmod").arg("+x").arg(&path).status().unwrap();
    };
    script("wrap", "exec \"$@\"");
    script("fake-x", "echo wrong");
    truefit_in(&dir, &["contract", "--real"]);
    let (_, out) = truefit_in(&dir, &["next", "--all"]);
    assert!(out["counts"].get("no-contract").is_none(), "{out:#}");
    let tasks = out["tasks"].as_array().unwrap();
    let kind = |k: &str| tasks.iter().find(|t| t["kind"] == k).unwrap().clone();
    let differ = kind("differing-case");
    assert_eq!(differ["files"][0], "tests/fake-x", "{differ:#}");
    assert!(differ["steps"].as_str().unwrap().contains("`tests/fake-x`"));
    // The real program is `real`'s word behind the same wrapper.
    assert!(
        differ["summary"]
            .as_str()
            .unwrap()
            .contains("unlike `echo`")
    );
    let without = kind("standin-without-faults");
    assert_eq!(without["files"][0], "tests/fake-x", "{without:#}");
    assert_eq!(without["evidence"]["run"], "tests/fake-x");
    let sha = without["evidence"]["sha256"].clone();
    let toml = std::fs::read_to_string(dir.join("truefit.toml")).unwrap();
    let marked = toml.replace(
        "real = [\"tests/wrap\", \"echo\"]\n",
        &format!("real = [\"tests/wrap\", \"echo\"]\nno_faults = {{ why = \"never fails\", sha256 = {sha} }}\n"),
    );
    std::fs::write(dir.join("truefit.toml"), marked).unwrap();
    let count = |dir: &Path| {
        let (_, out) = truefit_in(dir, &["next", "--all"]);
        out["counts"]["standin-without-faults"]
            .as_u64()
            .unwrap_or(0)
    };
    assert_eq!(count(&dir), 0);
    // Changing the wrapper is not changing the stand-in; changing the stand-in is.
    script("wrap", "# another wrapper\nexec \"$@\"");
    assert_eq!(count(&dir), 0);
    script("fake-x", "echo \"$@\"");
    assert_eq!(count(&dir), 1);
}

#[test]
fn a_stand_in_a_wrapper_runs_from_beside_itself_is_named_by_its_file_name() {
    let dir = config(
        "beside",
        r#"[contract]
standins = ["tests/fake-*"]
[[standin]]
name = "y"
run = ["tests/wrap", "fake-y"]
real = ["tests/wrap", "real-y"]
[[standin.case]]
name = "c"
"#,
    );
    std::fs::create_dir_all(dir.join("tests")).unwrap();
    for name in ["wrap", "fake-y"] {
        let path = dir.join("tests").join(name);
        std::fs::write(&path, "#!/bin/sh\nexec \"$(dirname \"$0\")/$@\"\n").unwrap();
        Command::new("chmod").arg("+x").arg(&path).status().unwrap();
    }
    let (_, out) = truefit_in(&dir, &["next", "--all"]);
    assert!(out["counts"].get("no-contract").is_none(), "{out:#}");
    let tasks = out["tasks"].as_array().unwrap();
    let task = tasks
        .iter()
        .find(|t| t["kind"] == "standin-without-faults")
        .unwrap();
    assert_eq!(task["files"][0], "tests/fake-y");
    assert!(task["steps"].as_str().unwrap().contains("`real-y`"));
    // Behind another wrapper than the stand-in's, the real program is `real[0]`.
    let toml = std::fs::read_to_string(dir.join("truefit.toml")).unwrap();
    let other = toml.replace(
        "[\"tests/wrap\", \"real-y\"]",
        "[\"other-wrap\", \"real-y\"]",
    );
    std::fs::write(dir.join("truefit.toml"), other).unwrap();
    let (_, out) = truefit_in(&dir, &["next", "--all"]);
    let steps = out["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["kind"] == "standin-without-faults")
        .unwrap()["steps"]
        .clone();
    assert!(steps.as_str().unwrap().contains("`other-wrap`"), "{steps}");
}

/// A repo whose stand-in `tests/fake-x` (its file `fake`, of `mode`) and
/// `tests/real-x` each run one case, `c`, behind a wrapper that execs what it is given.
fn wrapped(tag: &str, fake: &str, mode: &str) -> Tmp {
    let dir = config(
        tag,
        r#"[contract]
standins = ["tests/fake-*"]
[[standin]]
name = "x"
run = ["tests/wrap", "tests/fake-x"]
real = ["tests/wrap", "tests/real-x"]
[[standin.case]]
name = "c"
args = ["hi"]
"#,
    );
    std::fs::create_dir_all(dir.join("tests")).unwrap();
    for (name, body, mode) in [
        ("wrap", "#!/bin/sh\nexec \"$@\"\n", "755"),
        ("fake-x", fake, mode),
        ("real-x", "#!/bin/sh\necho \"real $0 $1\"\n", "755"),
    ] {
        let path = dir.join("tests").join(name);
        std::fs::write(&path, body).unwrap();
        let chmod = Command::new("chmod").arg(mode).arg(&path).status();
        assert!(chmod.unwrap().success());
    }
    dir
}

#[test]
fn a_stand_in_its_wrapper_cannot_start_fails_each_case() {
    for (tag, fake, mode, why) in [
        ("mode", "#!/bin/sh\n", "644", "not executable"),
        ("interpreter", "#!/no/such/sh\n", "755", "`/no/such/sh`"),
        ("directory", "#!/bin\n", "755", "`/bin`"),
        ("crlf", "#!/bin/sh\r\n", "755", "`/bin/sh\r`"),
        ("env", "#!/usr/bin/env no-such\n", "755", "`no-such`"),
        (
            "env-s",
            "#!/usr/bin/env -S no-such -x\n",
            "755",
            "`no-such`",
        ),
        ("gone", "", "755", "not found"),
    ] {
        let dir = wrapped(&format!("unstarted-{tag}"), fake, mode);
        if tag == "gone" {
            std::fs::remove_file(dir.join("tests/fake-x")).unwrap();
        }
        let (code, out) = truefit_in(&dir, &["contract"]);
        assert_eq!(code, Some(1), "{tag}: {out:#}");
        let case = &out["standins"][0]["cases"][0];
        assert_eq!(case["case"], "c", "{tag}: {out:#}");
        assert_eq!(case["result"], "cannot run", "{tag}: {out:#}");
        let fault = case["fault"].as_str().unwrap();
        assert!(
            fault.contains("`tests/fake-x`") && fault.contains(why),
            "{tag}: {fault}"
        );
    }
}

/// Only behind a wrapper is a stand-in read for whether it starts: one truefit
/// runs itself is started, and the fault is what starting it said.
#[test]
fn a_stand_in_run_without_a_wrapper_is_started_not_read_first() {
    let dir = wrapped("unwrapped", "#!/bin/sh\n", "644");
    let toml = std::fs::read_to_string(dir.join("truefit.toml")).unwrap();
    let direct = toml.replace(r#"["tests/wrap", "tests/fake-x"]"#, r#"["tests/fake-x"]"#);
    std::fs::write(dir.join("truefit.toml"), direct).unwrap();
    let (code, out) = truefit_in(&dir, &["contract"]);
    assert_eq!(code, Some(1), "{out:#}");
    let case = &out["standins"][0]["cases"][0];
    assert_eq!(case["result"], "cannot run", "{out:#}");
    let fault = case["fault"].as_str().unwrap();
    assert!(
        fault.starts_with("cannot run `") && !fault.contains("cannot be started"),
        "{fault}"
    );
}

#[test]
fn a_stand_in_that_rightly_exits_2_behind_its_wrapper_passes() {
    for (tag, first) in [
        ("sh", "#!/bin/sh"),
        ("env", "#!/usr/bin/env sh"),
        ("env-var", "#!/usr/bin/env -S A=b sh"),
    ] {
        let fake = format!("{first}\necho 'no such file' >&2\nexit 2\n");
        let dir = wrapped(&format!("exits-2-{tag}"), &fake, "755");
        let (code, out) = truefit_in(&dir, &["contract"]);
        assert_eq!(code, Some(0), "{tag}: {out:#}");
        assert_eq!(out["standins"][0]["cases"][0]["result"], "ran", "{tag}");
    }
}

#[test]
fn a_stand_in_that_is_a_module_its_wrapper_loads_need_not_be_executable() {
    let dir = wrapped("module", "echo \"module $1\"\n", "644");
    std::fs::write(dir.join("tests/wrap"), "#!/bin/sh\nexec sh \"$@\"\n").unwrap();
    let (code, out) = truefit_in(&dir, &["contract"]);
    assert_eq!(code, Some(0), "{out:#}");
    let (_, out) = truefit_in(&dir, &["contract", "--real"]);
    let case = &out["standins"][0]["cases"][0];
    assert_eq!(case["standin"]["stdout"], "module hi\n", "{out:#}");
}

#[test]
fn a_wrapper_is_given_each_sides_program_by_a_path_that_holds_where_the_case_runs_and_only_it() {
    let dir = wrapped("as-written", "#!/bin/sh\necho \"fake $0 $1\"\n", "755");
    let (code, out) = truefit_in(&dir, &["contract"]);
    assert_eq!(code, Some(0), "{out:#}");
    let toml = std::fs::read_to_string(dir.join("truefit.toml")).unwrap();
    let case = |run: &str, real: &str| {
        let toml = toml
            .replace(r#"["tests/wrap", "tests/fake-x"]"#, run)
            .replace(r#"["tests/wrap", "tests/real-x"]"#, real);
        std::fs::write(dir.join("truefit.toml"), toml).unwrap();
        let (_, out) = truefit_in(&dir, &["contract", "--real"]);
        out["standins"][0]["cases"][0].clone()
    };
    // Behind a wrapper, each side's own answer, its path as truefit.toml writes it.
    let both = case(
        r#"["tests/wrap", "tests/fake-x"]"#,
        r#"["tests/wrap", "tests/real-x"]"#,
    );
    assert_eq!(
        both["standin"]["stdout"], "fake tests/fake-x hi\n",
        "{both:#}"
    );
    assert_eq!(both["real"]["stdout"], "real tests/real-x hi\n", "{both:#}");
    // Only a program behind a wrapper is given by another path:
    // run by truefit itself, it says the path it was started by.
    let direct = case(r#"["tests/fake-x"]"#, r#"["tests/real-x"]"#);
    let said = direct["standin"]["stdout"].as_str().unwrap();
    assert!(said.starts_with("fake /") && said.ends_with("/tests/fake-x hi\n"));
    // A word with a `/` that names nothing, outside `standins`, is an argument.
    let argument = case(r#"["tests/real-x", "a/b"]"#, r#"["tests/fake-x"]"#);
    let said = argument["standin"]["stdout"].as_str().unwrap();
    assert!(said.ends_with("/tests/real-x a/b\n"), "{argument:#}");
    // `real` with no word in the stand-in's place is its own first word.
    let shorter = case(r#"["tests/wrap", "tests/fake-x"]"#, r#"["tests/wrap"]"#);
    assert_eq!(shorter["standin"]["stdout"], "fake tests/fake-x hi\n");
    assert_eq!(shorter["real"]["exit"], 127, "{shorter:#}");
}

/// A wrapper kept among the stand-ins is still the wrapper: the
/// stand-in is the word behind it, given absolute where the case runs.
#[test]
fn a_wrapper_under_the_stand_in_paths_is_not_the_stand_in() {
    let dir = config(
        "wrapper-among",
        r#"[[standin]]
name = "x"
run = ["tests/standins/wrap", "tests/standins/fake-x"]
real = ["tests/standins/wrap", "echo"]
[[standin.case]]
name = "c"
args = ["hi"]
"#,
    );
    std::fs::create_dir_all(dir.join("tests/standins")).unwrap();
    for (name, body) in [
        ("wrap", "#!/bin/sh\nexec \"$@\"\n"),
        ("fake-x", "#!/bin/sh\necho \"fake $0 $1\"\n"),
    ] {
        let path = dir.join("tests/standins").join(name);
        std::fs::write(&path, body).unwrap();
        Command::new("chmod").arg("+x").arg(&path).status().unwrap();
    }
    let (_, out) = truefit_in(&dir, &["contract", "--real"]);
    let case = &out["standins"][0]["cases"][0];
    assert_eq!(
        case["standin"]["stdout"], "fake tests/standins/fake-x hi\n",
        "{out:#}"
    );
    let (_, out) = truefit_in(&dir, &["next", "--all"]);
    let tasks = out["tasks"].as_array().unwrap();
    let task = (tasks.iter())
        .find(|t| t["kind"] == "standin-without-faults")
        .unwrap();
    assert_eq!(task["files"][0], "tests/standins/fake-x", "{task:#}");
}

#[test]
fn a_version_or_ready_command_past_fact_limit_is_killed_with_its_children_and_named() {
    let dir = config(
        "fact-limit",
        r#"[contract]
fact_limit = 1
[[standin]]
name = "hangs"
run = ["/bin/echo"]
real = ["echo"]
ready = ["./hang", "ready"]
[[standin.case]]
name = "c"
[[standin]]
name = "echo"
run = ["/bin/echo"]
real = ["echo"]
ready = ["true"]
version = ["./hang", "version"]
[[standin.case]]
name = "c"
"#,
    );
    // It starts a child that holds its stdout, and waits on it forever.
    let hang = dir.join("hang");
    std::fs::write(
        &hang,
        "#!/bin/sh\nsleep 600 &\necho $! > \"$1.pid\"\nwait\n",
    )
    .unwrap();
    Command::new("chmod").arg("+x").arg(&hang).status().unwrap();
    let gone = |which: &str| {
        let pid = std::fs::read_to_string(dir.join(format!("{which}.pid"))).unwrap();
        // A killed child is reaped by launchd soon after, not at once.
        (0..50).any(|_| {
            let alive = Command::new("kill")
                .args(["-0", pid.trim()])
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap()
                .success();
            std::thread::sleep(std::time::Duration::from_millis(20));
            !alive
        })
    };
    let start = std::time::Instant::now();
    let (code, out) = truefit_in(&dir, &["next", "--all"]);
    // echo's version, then hangs' ready in next's real run: a second each.
    assert!(start.elapsed().as_secs_f64() < 3.0, "{:?}", start.elapsed());
    assert_eq!(code, Some(0), "{out:#}");
    let stale = &out["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["kind"] == "stale-contract")
        .unwrap()["summary"];
    assert!(
        stale
            .as_str()
            .unwrap()
            .contains("`./hang ready` timed out after 1 s"),
        "{out:#}"
    );
    assert_eq!(
        out["counts"]["stale-contract"], 1,
        "the other stand-in is still read, and agrees: {out:#}"
    );
    assert!(
        out["notes"].as_array().unwrap().iter().any(|n| n
            .as_str()
            .unwrap()
            .contains("stand-in echo: `./hang version` timed out after 1 s")),
        "{out:#}"
    );
    assert!(gone("version"), "its child is left running");
    let start = std::time::Instant::now();
    let (code, out) = truefit_in(&dir, &["contract", "--real"]);
    assert!(start.elapsed().as_secs_f64() < 3.0, "{:?}", start.elapsed());
    assert_eq!(code, Some(1), "{out:#}");
    assert_eq!(out["standins"][0]["result"], "not run");
    assert_eq!(
        out["standins"][0]["why"],
        "`./hang ready` timed out after 1 s"
    );
    assert!(gone("ready"), "its child is left running");
    // A real run that passes still passes; its version is unknown, and why.
    assert_eq!(out["standins"][1]["result"], "pass", "{out:#}");
    assert!(out["standins"][1]["real_run"]["version"].is_null());
    assert_eq!(
        out["standins"][1]["version"],
        "`./hang version` timed out after 1 s"
    );
}

/// A concurrent promise held by a named test, with a bare `why` and `extra`.
fn cheaper(name: &str, extra: &str) -> String {
    format!(
        "[[promise]]\nname = \"{name}\"\nsays = \"A message lost in a crash is delivered again ({name}).\"\nsource = \"SPEC.md:1\"\ncheck = [\"test {name}\"]\nwhy = \"its test drives every crash point\"\n{extra}"
    )
}

/// `[promises]` whose suite lists the tests `names`.
fn listing(names: &str) -> String {
    format!("[promises]\nsources = []\ntests = \"printf '{names}'\"\n")
}

#[test]
fn a_concurrent_promises_why_holds_for_its_grace_from_registration_then_needs_an_end() {
    let today = utc_day(0);
    for (ago, extra, status) in [
        (0, "", "checked"),
        (30, "", "checked"),
        (31, "", "unchecked"),
        (400, "why_forever = true\n", "checked"),
        (400, "why_until = \"2999-01-01\"\n", "checked"),
        (400, &format!("why_until = \"{today}\"\n")[..], "checked"),
        (400, "why_until = \"2000-01-01\"\n", "unchecked"),
    ] {
        let dir = config(
            &format!("why-{ago}-{}", extra.len()),
            &(listing("redelivered\\n") + &cheaper("redelivered", extra)),
        );
        let _ = std::fs::remove_dir_all(dir.join(".git"));
        commit_on(&dir, &utc_day(ago));
        let (code, out) = truefit_in(&dir, &["promise"]);
        let p = &out["promises"][0];
        assert_eq!(p["status"], status, "{ago} days, {extra:?}: {out:#}");
        assert_eq!(code, Some(i32::from(status != "checked")), "{out:#}");
        // A bare `why` is warned while its grace lasts.
        let warned = extra.is_empty() && status == "checked";
        assert_eq!(
            p["warning"].is_string(),
            warned,
            "{ago} days, {extra:?}: {out:#}"
        );
        assert_eq!(
            out["next"].as_str().unwrap().contains("`why_until`"),
            warned,
            "{ago} days, {extra:?}: {out:#}"
        );
    }

    // The grace counts from the promise's registration: a `why` rewritten
    // since does not move it.
    let dir = config(
        "why-rewritten",
        &(listing("redelivered\\n") + &cheaper("redelivered", "")),
    );
    let _ = std::fs::remove_dir_all(dir.join(".git"));
    commit_on(&dir, "2000-01-01");
    let toml = std::fs::read_to_string(dir.join("truefit.toml")).unwrap();
    std::fs::write(
        dir.join("truefit.toml"),
        // The lines around its name changed today; its name did not.
        toml.replace("drives every crash point", "no sim exists yet")
            .replace("printf 'redelivered", "printf 'other\\nredelivered")
            .replace("[[promise]]", "[[promise]] # registered"),
    )
    .unwrap();
    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(1), "{out:#}");
    assert!(why(&out).contains("registered on 2000-01-01"), "{out:#}");
    assert!(why(&out).contains("no sim exists yet"), "{out:#}");

    // No history dates its registration: there is no grace to count.
    let dir = config(
        "why-nogit",
        &(listing("redelivered\\n") + &cheaper("redelivered", "")),
    );
    let _ = std::fs::remove_dir_all(dir.join(".git"));
    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(1), "{out:#}");
    assert!(why(&out).contains("no git history dates"), "{out:#}");
}

#[test]
fn a_why_end_is_declared_rightly_or_exits_2() {
    let promise = |lines: &str| {
        format!(
            "[[promise]]\nname = \"p\"\nsays = \"s\"\nsource = \"f:1\"\ncheck = [\"test\"]\n{lines}"
        )
    };
    for (bad, said) in [
        ("why_forever = true\n", "no `why`"),
        ("why = \" \"\nwhy_until = \"2999-01-01\"\n", "no `why`"),
        (
            "why = \"w\"\nwhy_until = \"soon\"\n",
            "no date and no issue",
        ),
        (
            "why = \"w\"\nwhy_until = \"org/fixture#0\"\n",
            "no date and no issue",
        ),
        (
            "why = \"w\"\nwhy_until = \"2999-01-01\"\nwhy_forever = true\n",
            "both",
        ),
    ] {
        let dir = config("why-faults", &promise(bad));
        let (code, out) = truefit_in(&dir, &["promise"]);
        assert_eq!(code, Some(2), "{bad}: {out:#}");
        assert!(
            out["error"][0]["fault"]
                .as_str()
                .unwrap_or("")
                .contains(said),
            "{bad}: {out:#}"
        );
    }
}

#[test]
fn a_repo_whose_concurrent_promises_have_cheaper_checks_and_no_model_owes_one() {
    let owed = |dir: &Path| {
        let (_, next) = truefit_in(dir, &["next", "--all"]);
        let tasks: Vec<Value> = next["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["kind"] == "model-owed")
            .cloned()
            .collect();
        assert!(tasks.len() <= 1, "{next:#}");
        tasks.into_iter().next()
    };
    let tests = listing("a\\nb\\nc\\n");
    let dir = config(
        "model-owed",
        &(tests.clone() + &cheaper("a", "") + &cheaper("c", "why_forever = true\n")),
    );
    let _ = std::fs::remove_dir_all(dir.join(".git"));
    let _ = std::fs::remove_dir_all(dir.join(".truefit"));
    commit_on(&dir, &utc_day(0));
    // One task for the repo; a promise no order can break is not in it.
    let task = owed(&dir).expect("a model-owed task");
    assert_eq!(task["evidence"]["promises"], serde_json::json!(["a"]));
    assert!(
        task["steps"].as_str().unwrap().contains("What to model"),
        "{task:#}"
    );
    let hash = task["evidence"]["hash"].as_str().unwrap();
    let (code, out) = truefit_in(
        &dir,
        &[
            "promise",
            "--mark",
            hash,
            "not",
            "--why",
            "one tick at a time under a lock",
        ],
    );
    assert_eq!(code, Some(0), "{out:#}");
    assert_eq!(owed(&dir), None);
    // A new promise of the kind asks again, for all.
    std::fs::write(
        dir.join("truefit.toml"),
        tests + &cheaper("a", "") + &cheaper("b", "") + &cheaper("c", "why_forever = true\n"),
    )
    .unwrap();
    let task = owed(&dir).expect("asked again");
    assert_eq!(task["evidence"]["promises"], serde_json::json!(["a", "b"]));
    // None owed where each says no order can break it.
    std::fs::write(
        dir.join("truefit.toml"),
        listing("a\\n") + &cheaper("a", "why_forever = true\n"),
    )
    .unwrap();
    assert_eq!(owed(&dir), None);
}

#[test]
fn marks_on_two_branches_merge_without_conflict_and_the_old_file_is_read_then_moved() {
    let dir = config("marks-merge", "");
    // Hashes of neighbouring sentences: in one file of every mark, sorted by
    // hash, two branches marking them would touch neighbouring lines.
    std::fs::write(
        dir.join("README.md"),
        "It never forgets.\n\nIt always answers.\n\nIt only reads.\n",
    )
    .unwrap();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {out:?}");
    };
    let (_, out) = truefit_in(&dir, &["promise"]);
    let unmarked = out["candidates"]["unmarked"].as_array().unwrap().clone();
    assert_eq!(unmarked.len(), 3, "{out:#}");
    let hash = |i: usize| unmarked[i]["hash"].as_str().unwrap().to_string();
    let (a, b, c) = (hash(0), hash(1), hash(2));

    // An old repo: its marks all in .truefit/promises.json. It is read.
    let old = serde_json::json!({ &a: {"mark": "not", "sentence": "It never forgets.", "source": "README.md:1"} });
    std::fs::create_dir_all(dir.join(".truefit")).unwrap();
    std::fs::write(dir.join(".truefit/promises.json"), format!("{old:#}\n")).unwrap();
    let (_, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(
        out["candidates"]["unmarked"].as_array().unwrap().len(),
        2,
        "{out:#}"
    );
    git(&["init", "-q", "-b", "main"]);
    git(&["add", "-A"]);
    git(&["commit", "-qm", "base"]);

    // Two branches each mark one sentence; the first write moves the old file.
    git(&["checkout", "-qb", "one"]);
    let (code, _) = truefit_in(&dir, &["promise", "--mark", &b, "not"]);
    assert_eq!(code, Some(1));
    assert!(!dir.join(".truefit/promises.json").exists());
    for h in [&a, &b] {
        let m: Value = serde_json::from_slice(
            &std::fs::read(dir.join(format!(".truefit/marks/{h}.json"))).unwrap(),
        )
        .unwrap();
        assert_eq!(m["mark"], "not", "{h}: {m:#}");
    }
    git(&["add", "-A"]);
    git(&["commit", "-qm", "one"]);
    git(&["checkout", "-q", "main"]);
    git(&["checkout", "-qb", "two"]);
    let (code, _) = truefit_in(&dir, &["promise", "--mark", &c, "not"]);
    assert_eq!(code, Some(1));
    git(&["add", "-A"]);
    git(&["commit", "-qm", "two"]);
    git(&["merge", "-q", "--no-edit", "one"]);

    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(0), "{out:#}");
    assert_eq!(
        out["candidates"]["unmarked"],
        serde_json::json!([]),
        "{out:#}"
    );
    assert!(!dir.join(".truefit/promises.json").exists());

    // A mark file that holds no object (a merge left it broken) marks
    // nothing: its sentence is unmarked again, and a merge tool's copy
    // beside it, not named `<hash>.json`, is no mark either.
    let marks = dir.join(".truefit/marks");
    let saved = std::fs::read(marks.join(format!("{c}.json"))).unwrap();
    std::fs::write(marks.join(format!("{c}.json.orig")), saved).unwrap();
    std::fs::write(marks.join(format!("{c}.json")), "<<<<<<<\n").unwrap();
    let (_, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(
        out["candidates"]["unmarked"][0]["hash"],
        c.as_str(),
        "{out:#}"
    );
    // An old file that cannot be removed once its marks moved is a fault.
    std::fs::create_dir(dir.join(".truefit/promises.json")).unwrap();
    let (code, out) = truefit_in(&dir, &["promise", "--mark", &c, "not"]);
    assert_eq!(code, Some(2), "{out:#}");
    let e = &out["error"][0];
    assert!(
        e["fault"]
            .as_str()
            .unwrap()
            .contains("cannot remove .truefit/promises.json"),
        "{out:#}"
    );
    assert!(
        e["fix"].as_str().unwrap().contains(".truefit/marks/ now"),
        "{out:#}"
    );
}

/// A fresh project: each file (path, text, executable), and truefit.toml
/// unless None.
fn project(name: &str, files: &[(&str, &str, bool)], toml: Option<&str>) -> Tmp {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    let dir = tmp(name);
    for (path, text, exec) in files {
        let file = dir.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, text).unwrap();
        #[cfg(unix)]
        {
            let mode = if *exec { 0o755 } else { 0o644 };
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
        }
        #[cfg(windows)]
        let _ = exec;
    }
    if let Some(toml) = toml {
        std::fs::write(dir.join("truefit.toml"), toml).unwrap();
    }
    dir
}

/// A file of a project: its path, its text, whether it is executable.
type File<'a> = (&'a str, &'a str, bool);

/// A project `truefit check` is run in: its name, its files, its
/// truefit.toml (None: none), the exit expected and the kinds failing.
type Checked<'a> = (&'a str, Vec<File<'a>>, Option<String>, i32, &'a [&'a str]);

/// A stand-in that answers `down` when TRUEFIT_FAULT names it.
const STANDIN: &str =
    "#!/bin/sh\n[ \"$TRUEFIT_FAULT\" = down ] && { echo down >&2; exit 1; }\necho ok\n";

/// A project `truefit check` passes: one stand-in beside a data fixture,
/// with its contract and fault, and one promise its test keeps.
const CHECKED: &str = r#"[promises]
tests = "echo keeps_jobs"

[[promise]]
name = "keeps-jobs"
says = "It never loses a job."
source = "README.md:1"
check = ["test keeps_jobs"]

[[standin]]
name = "demo"
run = ["tests/standins/demo"]
real = ["truefit-no-such-real-demo"]
faults = ["down"]

[[standin.case]]
name = "hello"

[[standin.case]]
name = "down"
fault = "down"
"#;

/// `truefit promise` reports a promise whose `says` no longer stands at its
/// `source` as `moved`, with `moved_to` where it stands now; a source with
/// no line is the whole file, and a file name may hold a colon.
#[test]
fn a_promise_whose_says_left_its_source_is_moved() {
    let promise = |name: &str, says: &str, source: &str| {
        format!(
            "[[promise]]\nname = \"{name}\"\nsays = \"{says}\"\nsource = \"{source}\"\ncheck = [\"test keeps_jobs\"]\n"
        )
    };
    let toml = [
        "[promises]\nsources = [\"README.md\", \"SPEC.md\"]\ntests = \"echo keeps_jobs\"\n".into(),
        promise("moved", "It never loses a job.", "README.md:1"),
        promise("whole-file", "It never loses a job.", "README.md"),
        promise("gone", "It never drops a job.", "README.md"),
        promise("colon", "Jobs run at most once.", "notes:2.md"),
        promise("elsewhere", "Jobs are kept in a queue.", "notes:2.md:1"),
    ]
    .concat();
    let files = [
        ("README.md", "Intro.\n\nIt never loses a job.\n", false),
        ("notes:2.md", "Jobs are kept.\n", false),
        ("SPEC.md", "Intro.\n\nJobs are kept in a queue.\n", false),
    ];
    let dir = project("promise-moved", &files, Some(&toml));
    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(1), "{out:#}");
    let got: Vec<(&str, &str)> = (out["promises"].as_array().unwrap().iter())
        .map(|p| (p["name"].as_str().unwrap(), p["status"].as_str().unwrap()))
        .collect();
    assert_eq!(
        got,
        [
            ("moved", "moved"),
            ("whole-file", "checked"),
            ("gone", "moved"),
            ("colon", "moved"),
            ("elsewhere", "moved")
        ],
        "{out:#}"
    );
    assert_eq!(out["promises"][0]["moved_to"], "README.md:3", "{out:#}");
    assert_eq!(out["promises"][4]["moved_to"], "SPEC.md:3", "{out:#}");
    assert!(out["next"].as_str().unwrap().contains("`moved`"), "{out:#}");
    // Where every promise stands at its source, nothing is said of `moved`.
    std::fs::write(
        dir.join("truefit.toml"),
        toml[..toml.find("[[promise]]\nname = \"gone").unwrap()]
            .replace("README.md:1", "README.md:3"),
    )
    .unwrap();
    let (code, out) = truefit_in(&dir, &["promise"]);
    assert_eq!(code, Some(0), "{out:#}");
    assert!(
        !out["next"].as_str().unwrap().contains("`moved`"),
        "{out:#}"
    );
}

/// `truefit check` passes a project only when every stand-in found has a
/// contract whose cases run and that declares its faults, and every promise
/// is registered, checked and named; each way of falling short fails it
/// with its own kind, and deleting the declarations hides nothing.
#[test]
fn check_fails_each_tie_left_out_and_passes_once_all_are_kept() {
    let base: &[(&str, &str, bool)] = &[
        ("tests/standins/demo", STANDIN, true),
        ("tests/standins/state.json", "{\"jobs\": []}\n", false),
        ("README.md", "It never loses a job.\n", false),
    ];
    let with = |more: &[(&'static str, &'static str, bool)]| -> Vec<(&str, &str, bool)> {
        base.iter().chain(more).copied().collect()
    };
    let wrap = "#!/bin/sh\nd=$(dirname \"$0\"); p=$1; shift; exec \"$d/fake/$p\" \"$@\"\n";
    let wrapped = r#"[[standin]]
name = "a"
run = ["tests/wrap", "a"]
real = ["truefit-no-such-real-a"]
faults = ["down"]
[[standin.case]]
name = "hello"
[[standin.case]]
name = "down"
fault = "down"
"#;
    let cases: Vec<Checked> = vec![
        ("empty", vec![], Some(String::new()), 0, &[]),
        ("checked", with(&[]), Some(CHECKED.into()), 0, &[]),
        // Removing truefit.toml, or its declarations, hides no stand-in.
        (
            "no-config",
            with(&[]),
            None,
            1,
            &["no-contract", "unmarked-candidate"],
        ),
        (
            "unregistered",
            // A program by its mode, its `#!` line, or its extension alone.
            with(&[
                ("tests/standins/other", STANDIN, true),
                ("tests/standins/sh-only", "#!/bin/sh\n", false),
                ("tests/standins/run.py", "print(1)\n", false),
            ]),
            Some(CHECKED.into()),
            1,
            &["no-contract", "no-contract", "no-contract"],
        ),
        (
            "wrapper",
            vec![
                ("tests/wrap", wrap, true),
                ("tests/fake/a", STANDIN, true),
                ("tests/fake/b", STANDIN, true),
            ],
            Some(format!(
                "{wrapped}{}",
                wrapped.replace("\"a\"", "\"b\"").replace("-a\"", "-b\"")
            )),
            0,
            &[],
        ),
        (
            "bad-path",
            with(&[("tools/demo", STANDIN, true)]),
            Some(format!(
                "[contract]\nstandins = [\"tests/stand-ins/*\"]\n{}",
                CHECKED.replace("tests/standins/demo\"]", "tools/demo\"]")
            )),
            1,
            &["no-contract", "empty-path", "outside-paths"],
        ),
        (
            "case-fails",
            vec![("tests/standins/demo", STANDIN, false), base[2]],
            Some(CHECKED.into()),
            1,
            &["failing-case"],
        ),
        (
            "no-faults",
            with(&[]),
            Some(
                CHECKED
                    .replace("faults = [\"down\"]\n", "")
                    .replace("fault = \"down\"\n", "")
                    .replace("test keeps_jobs\"", "contract demo\""),
            ),
            1,
            // A promise kept through a stand-in that cannot fail is unreached.
            &["standin-without-faults", "unreached-promise"],
        ),
        (
            "unmarked",
            with(&[("SPEC.md", "Each job runs at most once.\n", false)]),
            Some(CHECKED.into()),
            1,
            &["unmarked-candidate"],
        ),
        (
            "renamed",
            with(&[]),
            Some(CHECKED.replace("echo keeps_jobs", "echo keeps_jobs_v2")),
            1,
            &["unchecked-promise"],
        ),
        (
            "unnamed",
            with(&[]),
            Some(CHECKED.replace("test keeps_jobs\"", "test\"")),
            1,
            &["unnamed-promise"],
        ),
        (
            "no-source",
            with(&[]),
            Some(CHECKED.replace("README.md:1", "GONE.md:1")),
            1,
            &["missing-source"],
        ),
        // A promise whose `says` no longer stands at its `source` fails,
        // naming where it stands now, or that it stands nowhere.
        (
            "moved",
            vec![
                base[0],
                base[1],
                ("README.md", "Intro.\n\nIt never\nloses a job.\n", false),
            ],
            Some(CHECKED.into()),
            1,
            &["moved-promise"],
        ),
        (
            "gone",
            vec![base[0], base[1], ("README.md", "Jobs are kept.\n", false)],
            Some(CHECKED.into()),
            1,
            &["moved-promise"],
        ),
        (
            "lister-fails",
            with(&[]),
            Some(CHECKED.replace("echo keeps_jobs", "exit 3")),
            2,
            &[],
        ),
        (
            "fault-without-case",
            with(&[]),
            Some(CHECKED.replace("fault = \"down\"\n", "")),
            2,
            &[],
        ),
    ];
    for (name, files, toml, exit, kinds) in cases {
        let dir = project(&format!("check-{name}"), &files, toml.as_deref());
        let (code, out) = truefit_in(&dir, &["check"]);
        assert_eq!(code, Some(exit), "{name}: {out:#}");
        if exit == 2 {
            assert!(out["error"][0]["fix"].is_string(), "{name}: {out:#}");
            continue;
        }
        let failing = out["failing"].as_array().unwrap();
        let got: Vec<&str> = failing
            .iter()
            .map(|f| f["kind"].as_str().unwrap())
            .collect();
        assert_eq!(got, kinds, "{name}: {out:#}");
        for f in failing {
            assert!(
                f["fix"].is_string() && f["files"].is_array(),
                "{name}: {f:#}"
            );
        }
        // A data fixture beside the stand-ins is never one.
        assert!(!out.to_string().contains("state.json"), "{name}: {out:#}");
        let said = |kind: &str, key: &str| {
            let f = failing.iter().find(|f| f["kind"] == kind).unwrap();
            f[key].as_str().unwrap().to_string()
        };
        let next = out["next"].as_str().unwrap();
        match name {
            "moved" => {
                let fix = said("moved-promise", "fix");
                assert!(fix.contains("README.md:3"), "{fix}");
                assert!(said("moved-promise", "summary").contains("keeps-jobs"));
            }
            "gone" => {
                let fix = said("moved-promise", "fix");
                assert!(fix.contains("remove"), "{fix}");
            }
            // Each case that cannot run is named; one that ran is not.
            "case-fails" => {
                let c = said("failing-case", "summary");
                assert!(
                    c.contains("\"case\":\"hello\"") && !c.contains("\"ran\""),
                    "{c}"
                );
            }
            // Marked a promise, it fails until a [[promise]] registers it.
            "unmarked" => {
                let fix = said("unmarked-candidate", "fix");
                let hash = fix
                    .split("--mark ")
                    .nth(1)
                    .unwrap()
                    .split(' ')
                    .next()
                    .unwrap();
                truefit_in(&dir, &["promise", "--mark", hash, "promise"]);
                let (_, out) = truefit_in(&dir, &["check"]);
                assert_eq!(out["failing"][0]["kind"], "unregistered-promise", "{out:#}");
            }
            "empty" => {
                let sources = serde_json::json!(["SPEC.md", "README.md", "docs/adr/*.md"]);
                assert_eq!(out["promises"]["sources"], sources);
                assert!(next.starts_with("nothing to check"), "{next}");
            }
            "checked" | "wrapper" => {
                assert!(next.starts_with("nothing: every"), "{next}");
                assert_eq!(out["promises"]["checked"], u64::from(name == "checked"));
            }
            "no-config" => {
                let demo = serde_json::json!(["tests/standins/demo"]);
                assert_eq!(out["standins"]["unregistered"], demo);
                assert!(next.contains("none has a contract"), "{next}");
            }
            _ => {}
        }
    }
}

/// A repo with 11 stand-ins, 2 of them registered, and 3 candidates
/// unmarked: `contract` passes, `check` fails on each of the 12, and `next`
/// still gives them as tasks.
#[test]
fn check_blocks_eleven_stand_ins_with_two_registered_and_next_still_gives_the_tasks() {
    let names: Vec<String> = (1..=11).map(|i| format!("tests/fake/s{i:02}")).collect();
    let mut files: Vec<(&str, &str, bool)> =
        names.iter().map(|n| (n.as_str(), STANDIN, true)).collect();
    files.push((
        "README.md",
        "It never drops a job. It always retries. It runs only on Mondays.\n",
        false,
    ));
    let mut toml = String::from("[contract]\nstandins = [\"tests/fake/*\"]\n");
    for n in &names[..2] {
        let name = n.rsplit('/').next().unwrap();
        toml += &format!(
            "[[standin]]\nname = \"{name}\"\nrun = [\"{n}\"]\nreal = [\"truefit-no-such-{name}\"]\nfaults = [\"down\"]\n[[standin.case]]\nname = \"hello\"\n[[standin.case]]\nname = \"down\"\nfault = \"down\"\n"
        );
    }
    let dir = project("check-eleven", &files, Some(&toml));
    let (code, out) = truefit_in(&dir, &["contract"]);
    assert_eq!(
        (code, &out["checked"]),
        (Some(0), &serde_json::json!(2)),
        "{out:#}"
    );
    let (code, out) = truefit_in(&dir, &["check"]);
    assert_eq!(code, Some(1), "{out:#}");
    let s = &out["standins"];
    assert_eq!(
        (&s["found"], &s["registered"]),
        (&serde_json::json!(11), &serde_json::json!(2))
    );
    assert_eq!(s["unregistered"].as_array().unwrap().len(), 9);
    assert_eq!(out["promises"]["unmarked"], 3);
    assert!(
        !out["next"]
            .as_str()
            .unwrap()
            .contains("none has a contract"),
        "{out:#}"
    );
    assert_eq!(out["failing"].as_array().unwrap().len(), 12);
    let (code, out) = truefit_in(&dir, &["next", "--all"]);
    assert_eq!(code, Some(0), "{out:#}");
    assert_eq!(out["counts"]["no-contract"], 9, "{out:#}");
    assert_eq!(out["counts"]["unregistered-promise"], 1, "{out:#}");
}

/// A contract behind a wrapper, with a module its stand-in loads (`inputs`)
/// and a case dir, beside a second contract: what its real run is bound to.
const BOUND: &str = r#"[[standin]]
name = "e"
run = ["tests/wrap", "tests/standins/fake-echo"]
real = ["tests/wrap", "echo"]
inputs = ["tests/standins/lib.sh"]
no_faults = { why = "echo cannot fail", sha256 = "-" }

[[standin.case]]
name = "hi"
dir = "cases/hi"
args = ["hi"]

[[standin]]
name = "other"
run = ["/bin/echo"]
real = ["echo"]

[[standin.case]]
name = "c"
args = ["x"]
"#;

fn bound(tag: &str) -> Tmp {
    project(
        tag,
        &[
            ("tests/wrap", "#!/bin/sh\nexec \"$@\"\n", true),
            (
                "tests/standins/fake-echo",
                "#!/bin/sh\n. \"$(dirname \"$0\")/lib.sh\"\necho \"$@\"\n",
                true,
            ),
            ("tests/standins/lib.sh", "# loaded by fake-echo\n", false),
            ("cases/hi/data.txt", "data\n", false),
        ],
        Some(BOUND),
    )
}

/// `truefit check`'s judgment of stand-in `name`'s real run: None when it
/// holds, else why not. Asserts check ran nothing real and wrote nothing.
fn stale_in_check(dir: &Path, name: &str) -> Option<Vec<String>> {
    let (_, out) = truefit_in(dir, &["check"]);
    let runs = &out["real_runs"];
    if runs["fresh"].as_array().unwrap().iter().any(|n| n == name) {
        return None;
    }
    let stale = (runs["stale"].as_array().unwrap().iter())
        .find(|s| s["name"] == name)
        .unwrap_or_else(|| panic!("{out:#}"));
    let accept = stale["accept"].as_str().unwrap();
    assert!(
        accept.starts_with(&format!("truefit contract --real {name}")),
        "{accept}"
    );
    Some(serde_json::from_value(stale["why"].clone()).unwrap())
}

/// A real run's record binds the contract's inputs by digest: a change to
/// any of them makes it stale at once, in `check` (which runs nothing real)
/// and in `next`, and naming which; a change to anything else does not.
#[test]
fn a_real_run_is_stale_once_any_input_of_its_contract_changes_and_only_then() {
    let dir = bound("bound");
    let (code, out) = truefit_in(&dir, &["contract", "--real"]);
    assert_eq!(code, Some(0), "{out:#}");
    let record: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join(".truefit/e.json")).unwrap())
            .unwrap();
    let inputs: Vec<&String> = record["inputs"].as_object().unwrap().keys().collect();
    assert_eq!(
        inputs,
        [
            "cases/hi/data.txt",
            "tests/standins/fake-echo",
            "tests/standins/lib.sh",
            "tests/wrap",
            "truefit.toml [[standin]]"
        ]
    );
    assert_eq!(record["cases"], serde_json::json!({"hi": "agree"}));
    assert_eq!(record["digest"].as_str().unwrap().len(), 64);
    assert_eq!(stale_in_check(&dir, "e"), None);
    let (_, fresh) = truefit_in(&dir, &["check"]);

    // Each input in turn, the stand-in changed with the real program's version the same among them.
    let toml = |from: &str, to: &str| {
        let text = BOUND.replacen(from, to, 1);
        assert_ne!(text, BOUND);
        ("truefit.toml", text, "truefit.toml [[standin]]")
    };
    let file = |path: &'static str| {
        let text = std::fs::read_to_string(dir.join(path)).unwrap() + "# changed\n";
        (path, text, path)
    };
    for (path, text, named) in [
        file("tests/standins/fake-echo"),
        file("tests/wrap"),
        file("tests/standins/lib.sh"),
        file("cases/hi/data.txt"),
        toml("args = [\"hi\"]", "args = [\"ho\"]"),
        toml("\"echo\"]\ninputs", "\"/bin/echo\"]\ninputs"),
        toml(
            "dir = \"cases/hi\"\n",
            "dir = \"cases/hi\"\nstdin = \"x\"\n",
        ),
        toml("name = \"hi\"\n", "name = \"hi\"\nfiles = [\"out\"]\n"),
        toml(
            "no_faults = { why = \"echo cannot fail\", sha256 = \"-\" }\n",
            "faults = [\"f\"]\n[[standin.case]]\nname = \"f\"\nfault = \"f\"\n",
        ),
        toml(
            "inputs = [",
            "normalise = [{ pattern = 'x', replace = 'y' }]\ninputs = [",
        ),
        toml("inputs = [", "compare = [\"exit\"]\ninputs = ["),
    ] {
        let was = std::fs::read(dir.join(path)).unwrap();
        std::fs::write(dir.join(path), &text).unwrap();
        let why = stale_in_check(&dir, "e").unwrap_or_else(|| panic!("{path}: still fresh"));
        assert_eq!(
            why,
            [format!("its inputs changed since: {named}")],
            "{path}"
        );
        let (_, next) = truefit_in(&dir, &["next", "--all"]);
        let notes = next["notes"].to_string();
        assert!(
            notes.contains("stand-in e is stale (its inputs changed since"),
            "{next:#}"
        );
        std::fs::write(dir.join(path), was).unwrap();
        assert_eq!(stale_in_check(&dir, "e"), None, "{path} put back");
    }

    // A file gone from a case dir is a change too.
    let data = dir.join("cases/hi/data.txt");
    let was = std::fs::read(&data).unwrap();
    std::fs::remove_file(&data).unwrap();
    let why = stale_in_check(&dir, "e").unwrap();
    assert_eq!(why, ["its inputs changed since: cases/hi/data.txt"]);
    std::fs::write(&data, was).unwrap();

    // Comments, order, what only describes it, and another contract are no input.
    let reordered = format!(
        "# a comment\n{}",
        BOUND
            .replace("name = \"e\"\n", "name = \"e\"\nneeds = \"echo\"\n")
            .replace("echo cannot fail", "echo never fails")
            .replace("args = [\"x\"]", "args = [\"y\"]")
    );
    std::fs::write(dir.join("truefit.toml"), reordered).unwrap();
    std::fs::write(dir.join("README.md"), "unrelated\n").unwrap();
    assert_eq!(stale_in_check(&dir, "e"), None);
    assert!(stale_in_check(&dir, "other").unwrap()[0].contains("its inputs changed since"));
    let (_, stale) = truefit_in(&dir, &["check"]);
    assert_eq!(
        stale["failing"], fresh["failing"],
        "a stale real run fails no gate"
    );
}

/// A run of every case again with nothing changed records the same; one
/// whose real side now answers otherwise records which parts differ and
/// keeps the last pass, writing neither side's output anywhere.
#[test]
fn a_rerun_records_the_same_and_a_differing_one_keeps_no_output() {
    let dir = bound("rerun");
    let read = |f: &str| std::fs::read_to_string(dir.join(".truefit").join(f)).unwrap();
    assert_eq!(truefit_in(&dir, &["contract", "--real", "e"]).0, Some(0));
    let first = read("e.json");
    assert_eq!(truefit_in(&dir, &["contract", "--real", "e"]).0, Some(0));
    assert_eq!(read("e.json"), first, "the same inputs, the same record");

    let fake = dir.join("tests/standins/fake-echo");
    std::fs::write(&fake, "#!/bin/sh\necho secret-token-123\n").unwrap();
    let (code, out) = truefit_in(&dir, &["contract", "--real", "e"]);
    assert_eq!(code, Some(1), "{out:#}");
    assert_eq!(read("e.json"), first, "a differing run refreshes no pass");
    let differ: Value = serde_json::from_str(&read("e.differ.json")).unwrap();
    assert_eq!(differ["differ"], serde_json::json!({"hi": ["stdout"]}));
    assert_eq!(differ["cases"], serde_json::json!({"hi": "differ"}));
    assert_ne!(
        differ["digest"],
        serde_json::from_str::<Value>(&first).unwrap()["digest"]
    );
    assert!(!read("e.differ.json").contains("secret-token-123"));
    // The one who ran it sees both answers.
    assert_eq!(
        out["standins"][0]["cases"][0]["standin"]["stdout"],
        "secret-token-123\n"
    );
    let (_, next) = truefit_in(&dir, &["next", "--all"]);
    let task = (next["tasks"].as_array().unwrap().iter())
        .find(|t| t["kind"] == "differing-case")
        .unwrap_or_else(|| panic!("{next:#}"));
    assert_eq!(task["summary"], "stand-in e answers unlike `echo` in hi");
    assert_eq!(
        task["evidence"]["real_run"]["answers"][0]["standin"]["stdout"],
        "secret-token-123\n"
    );
}

/// A declared input that is not there fails the check and is no real run;
/// a case not run keeps the last differing record; an input changed while
/// the run ran records nothing.
#[test]
fn a_missing_input_a_case_not_run_and_an_input_changed_mid_run_record_nothing() {
    let dir = bound("missing-input");
    std::fs::remove_file(dir.join("tests/standins/lib.sh")).unwrap();
    let (code, out) = truefit_in(&dir, &["check"]);
    assert_eq!(code, Some(1), "{out:#}");
    let kinds: Vec<&Value> = out["failing"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| &f["kind"])
        .collect();
    assert!(kinds.contains(&&Value::from("missing-input")), "{out:#}");
    let (code, out) = truefit_in(&dir, &["contract", "--real", "e"]);
    assert_eq!(code, Some(1), "{out:#}");
    assert_eq!(out["standins"][0]["result"], "not run");
    assert!(
        out["standins"][0]["why"]
            .as_str()
            .unwrap()
            .contains("`tests/standins/lib.sh`")
    );
    assert!(!dir.join(".truefit/e.json").exists());

    // A partial run: the case that ran agrees, the other is not run here.
    let dir = bound("partial");
    let toml = BOUND.replace(
        "[[standin]]\nname = \"other\"",
        "[[standin.case]]\nname = \"offline\"\nready = [\"false\"]\nneeds = \"no network\"\n\n[[standin]]\nname = \"other\"",
    );
    std::fs::write(dir.join("truefit.toml"), &toml).unwrap();
    std::fs::create_dir_all(dir.join(".truefit")).unwrap();
    std::fs::write(
        dir.join(".truefit/e.differ.json"),
        "{\"differ\": {\"offline\": [\"stdout\"]}}\n",
    )
    .unwrap();
    let (code, out) = truefit_in(&dir, &["contract", "--real", "e"]);
    assert_eq!(code, Some(1), "{out:#}");
    assert_eq!(out["standins"][0]["result"], "not run");
    assert!(
        !dir.join(".truefit/e.json").exists(),
        "not run refreshes no pass"
    );
    assert!(
        dir.join(".truefit/e.differ.json").exists(),
        "nor clears a difference it did not rerun"
    );

    // The real side edits the stand-in while the run runs.
    let dir = bound("race");
    let edit = dir.join("edit");
    std::fs::write(
        &edit,
        format!(
            "#!/bin/sh\necho '# edited' >> {}\necho \"$@\"\n",
            dir.join("tests/standins/fake-echo").display()
        ),
    )
    .unwrap();
    Command::new("chmod").arg("+x").arg(&edit).status().unwrap();
    std::fs::write(
        dir.join("truefit.toml"),
        BOUND.replace("\"echo\"]\ninputs", "\"./edit\"]\ninputs"),
    )
    .unwrap();
    let (code, out) = truefit_in(&dir, &["contract", "--real", "e"]);
    assert_eq!(code, Some(1), "{out:#}");
    assert!(
        out["standins"][0]["fault"]
            .as_str()
            .unwrap()
            .contains("changed while it ran"),
        "{out:#}"
    );
    assert!(!dir.join(".truefit/e.json").exists());
}

/// A record an older truefit wrote, a date and a version, is read and
/// stale until its contract's real run is run again, which rewrites it.
#[test]
fn a_record_without_a_digest_is_stale_until_run_again() {
    let dir = bound("old-record");
    std::fs::create_dir_all(dir.join(".truefit")).unwrap();
    let today = String::from_utf8(
        Command::new("date")
            .args(["-u", "+%F"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    std::fs::write(
        dir.join(".truefit/e.json"),
        format!("{{\"date\": \"{}\", \"version\": null}}\n", today.trim()),
    )
    .unwrap();
    let why = stale_in_check(&dir, "e").unwrap();
    assert_eq!(why.len(), 1, "{why:?}");
    assert!(
        why[0].contains("binds no inputs") && why[0].contains("run it again"),
        "{why:?}"
    );
    let (_, plain) = truefit_in(&dir, &["contract"]);
    assert_eq!(plain["standins"][0]["real_run"]["date"], today.trim());
    assert_eq!(truefit_in(&dir, &["contract", "--real", "e"]).0, Some(0));
    assert_eq!(stale_in_check(&dir, "e"), None);
}

/// truefit in `dir` with `targets` as the user's targets file.
fn truefit_targets(dir: &Path, targets: &str, args: &[&str]) -> (Option<i32>, Value) {
    let file = dir.join("targets.toml");
    std::fs::write(&file, targets).unwrap();
    answer(
        Command::new(env!("CARGO_BIN_EXE_truefit"))
            .args(args)
            .current_dir(dir)
            .env("TRUEFIT_TARGETS", &file),
    )
}

/// The bound project as a repo whose origin is github.com/o/r, with an
/// executable `name` holding `body`, as a target's `via` or `truefit`.
fn targeted(tag: &str, scripts: &[(&str, String)]) -> Tmp {
    let dir = bound(tag);
    git_in(&dir, &["init", "-q"]);
    git_in(&dir, &["remote", "add", "origin", "git@github.com:o/r.git"]);
    for (name, body) in scripts {
        std::fs::write(dir.join(name), body).unwrap();
        Command::new("chmod")
            .arg("+x")
            .arg(dir.join(name))
            .status()
            .unwrap();
    }
    dir
}

fn hostname() -> String {
    let out = Command::new("hostname").arg("-s").output().unwrap().stdout;
    String::from_utf8(out).unwrap().trim().to_lowercase()
}

/// A target `mini` reached through `via` (a script that runs the line it is
/// given here, as ssh would there), whose host is `host`.
fn mini(via: &str, host: &str, truefit: &str, repos: &str) -> String {
    format!(
        "[target.mini]\nhost = \"{host}\"\nvia = [\"{via}\"]\ntruefit = \"{truefit}\"\nrepos = [{repos}]\n"
    )
}

/// `--on <target>` runs the contract there on the inputs as they are here,
/// checks the host, the truefit and the inputs' digest it answers, and
/// records the target; anything else is not run and records nothing, never
/// run here in its place.
#[test]
fn a_real_run_on_a_target_is_verified_and_recorded_and_never_falls_back_here() {
    let bin = env!("CARGO_BIN_EXE_truefit");
    let via = |dir: &Path| {
        format!(
            "#!/bin/sh\necho via >> {}\nexec sh -c \"$1\"\n",
            dir.join("via.log").display()
        )
    };
    let dir = targeted("target", &[]);
    std::fs::write(dir.join("via"), via(&dir)).unwrap();
    Command::new("chmod")
        .arg("+x")
        .arg(dir.join("via"))
        .status()
        .unwrap();
    let here = hostname();
    let repo = "\"github.com/o/r\"";
    let good = mini(&dir.join("via").display().to_string(), &here, bin, repo);
    let (code, out) = truefit_targets(&dir, &good, &["contract", "--real", "e", "--on", "mini"]);
    assert_eq!(code, Some(0), "{out:#}");
    let record: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join(".truefit/e.json")).unwrap())
            .unwrap();
    assert_eq!(record["target"], "mini");
    assert_eq!(record["cases"], serde_json::json!({"hi": "agree"}));
    assert!(
        !record.to_string().contains(&here),
        "no host name in the repo"
    );
    let first = record["digest"].clone();
    assert_eq!(
        std::fs::read_to_string(dir.join("via.log")).unwrap(),
        "via\n"
    );

    // Each run that is not the one asked for: not run, the record as it was, nothing run here.
    let bad = |name: &str, targets: String, why: &str| {
        std::fs::remove_file(dir.join("via.log")).ok();
        let (code, out) =
            truefit_targets(&dir, &targets, &["contract", "--real", "e", "--on", "mini"]);
        assert_eq!(code, Some(1), "{name}: {out:#}");
        let s = &out["standins"][0];
        assert_eq!(s["result"], "not run", "{name}: {out:#}");
        let said = s["why"].as_str().unwrap();
        assert!(
            said.starts_with("on target `mini`: ") && said.contains(why),
            "{name}: {said}"
        );
        let now: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join(".truefit/e.json")).unwrap())
                .unwrap();
        assert_eq!(now["digest"], first, "{name}");
    };
    let script = |name: &str, body: String| {
        let path = dir.join(name);
        std::fs::write(&path, body).unwrap();
        Command::new("chmod").arg("+x").arg(&path).status().unwrap();
        path.display().to_string()
    };
    let via_path = dir.join("via").display().to_string();
    bad(
        "another host answers",
        mini(&via_path, "elsewhere", bin, repo),
        "answered from host",
    );
    let down = script(
        "down",
        "#!/bin/sh\necho 'ssh: connect to host mini port 22: Connection refused' >&2\nexit 255\n"
            .into(),
    );
    bad(
        "unreachable",
        mini(&down, &here, bin, repo),
        "Connection refused",
    );
    let hang = script("hang", "#!/bin/sh\nsleep 600\n".into());
    std::fs::write(
        dir.join("truefit.toml"),
        format!("[contract]\nreal_limit = 1\n{BOUND}"),
    )
    .unwrap();
    let start = std::time::Instant::now();
    bad(
        "timed out",
        mini(&hang, &here, bin, repo),
        "real_limit (1 s)",
    );
    assert!(start.elapsed().as_secs_f64() < 5.0, "{:?}", start.elapsed());
    std::fs::write(dir.join("truefit.toml"), BOUND).unwrap();
    let older = script(
        "older",
        format!(
            "#!/bin/sh\n{bin} \"$@\" | sed 's/\"by\": \"truefit [^\"]*\"/\"by\": \"truefit 0.0.1\"/'\n"
        ),
    );
    bad(
        "another truefit",
        mini(&via_path, &here, &older, repo),
        "truefit 0.0.1",
    );
    let edits = script(
        "edits",
        format!("#!/bin/sh\necho '# there' >> tests/standins/fake-echo\nexec {bin} \"$@\"\n"),
    );
    bad(
        "other inputs",
        mini(&via_path, &here, &edits, repo),
        "digests differ",
    );
    assert!(
        !std::fs::read_to_string(dir.join("tests/standins/fake-echo"))
            .unwrap()
            .contains("there")
    );

    // The user's file alone names a target and the repos it may run: never the repo.
    for (targets, said) in [
        ("".to_string(), "no target `mini`"),
        (
            mini(&via_path, &here, bin, "\"github.com/o/other\""),
            "does not list this repo (github.com/o/r)",
        ),
    ] {
        std::fs::remove_file(dir.join("via.log")).ok();
        let (code, out) =
            truefit_targets(&dir, &targets, &["contract", "--real", "e", "--on", "mini"]);
        assert_eq!(code, Some(2), "{out:#}");
        assert!(
            out["error"][0]["fault"].as_str().unwrap().contains(said),
            "{out:#}"
        );
        assert!(!dir.join("via.log").exists(), "nothing ran there");
    }
}

/// A contract that names its target is run only there: here, `--real`
/// alone does not run it and names `--on`; another target's run is no
/// evidence; `check` holds a record from elsewhere stale; and `next` neither
/// runs it nor reads its version here, asking for the run on its target.
#[test]
fn a_contract_with_a_target_is_run_and_judged_only_as_its_targets() {
    let bin = env!("CARGO_BIN_EXE_truefit");
    let dir = targeted("declared", &[]);
    let via = dir.join("via");
    std::fs::write(&via, "#!/bin/sh\nexec sh -c \"$1\"\n").unwrap();
    Command::new("chmod").arg("+x").arg(&via).status().unwrap();
    let toml = BOUND.replacen(
        "name = \"e\"\n",
        "name = \"e\"\ntarget = \"mini\"\nversion = [\"sh\", \"-c\", \"touch version-ran; echo 1.0\"]\n",
        1,
    );
    std::fs::write(dir.join("truefit.toml"), &toml).unwrap();
    let targets = mini(
        &via.display().to_string(),
        &hostname(),
        bin,
        "\"github.com/o/r\"",
    ) + &mini(
        &via.display().to_string(),
        &hostname(),
        bin,
        "\"github.com/o/r\"",
    )
    .replace("mini]", "other]");

    let (code, out) = truefit_targets(&dir, &targets, &["contract", "--real", "e"]);
    assert_eq!(code, Some(1), "{out:#}");
    assert!(
        out["standins"][0]["why"]
            .as_str()
            .unwrap()
            .contains("--on mini"),
        "{out:#}"
    );
    let (code, out) = truefit_targets(
        &dir,
        &targets,
        &["contract", "--real", "e", "--on", "other"],
    );
    assert_eq!(code, Some(1), "{out:#}");
    assert!(
        out["standins"][0]["why"]
            .as_str()
            .unwrap()
            .contains("its target is `mini`"),
        "{out:#}"
    );
    assert!(!dir.join(".truefit/e.json").exists());

    // A record from no named target, of the same inputs: stale for a contract that names one.
    let local = toml.replace("target = \"mini\"\n", "");
    std::fs::write(dir.join("truefit.toml"), &local).unwrap();
    assert_eq!(truefit_in(&dir, &["contract", "--real", "e"]).0, Some(0));
    std::fs::write(dir.join("truefit.toml"), &toml).unwrap();
    let why = stale_in_check(&dir, "e").unwrap();
    assert_eq!(why, ["it ran on no target, not on its target `mini`"]);
    std::fs::remove_file(dir.join("version-ran")).unwrap();
    let (_, next) = truefit_targets(&dir, "", &["next", "--all"]);
    let task = (next["tasks"].as_array().unwrap().iter())
        .find(|t| t["kind"] == "stale-contract")
        .unwrap_or_else(|| panic!("{next:#}"));
    assert_eq!(task["accept"], "truefit contract --real e --on mini");
    assert!(
        task["summary"]
            .as_str()
            .unwrap()
            .contains("only its target `mini` runs it"),
        "{task:#}"
    );
    assert!(
        !dir.join("version-ran").exists(),
        "next ran its version command here"
    );

    let (code, out) = truefit_targets(&dir, &targets, &["contract", "--real", "e", "--on", "mini"]);
    assert_eq!(code, Some(0), "{out:#}");
    assert_eq!(stale_in_check(&dir, "e"), None);
    let record: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join(".truefit/e.json")).unwrap())
            .unwrap();
    assert_eq!(
        (&record["target"], &record["version"]),
        (&"mini".into(), &"1.0".into())
    );
}

/// The edges of a run on a target: the targets file read from the user's
/// config directory, and refused when it is no TOML; a target with no `via`
/// that is this host, and one that is not; a `via` that cannot start; and a
/// run there that differs in one case, cannot run another, and finds the
/// real program of a second contract missing.
#[test]
fn a_target_without_via_is_this_host_or_not_run_and_a_run_there_reports_as_one_here() {
    let bin = env!("CARGO_BIN_EXE_truefit");
    let dir = targeted("target-edges", &[]);
    let via = dir.join("via");
    std::fs::write(&via, "#!/bin/sh\nexec sh -c \"$1\"\n").unwrap();
    Command::new("chmod").arg("+x").arg(&via).status().unwrap();
    let config = dir.join("config/truefit");
    std::fs::create_dir_all(&config).unwrap();
    // truefit on the PATH, where a target with no `truefit` finds it.
    let bin_dir = Path::new(bin).parent().unwrap().display().to_string();
    let path = format!("{bin_dir}:{}", std::env::var("PATH").unwrap());
    let on = |targets: &str, args: &[&str]| {
        std::fs::write(config.join("targets.toml"), targets).unwrap();
        answer(
            Command::new(bin)
                .args(args)
                .current_dir(&dir)
                .env_remove("TRUEFIT_TARGETS")
                .env("PATH", path.clone())
                .env("XDG_CONFIG_HOME", dir.join("config")),
        )
    };
    let real_e = ["contract", "--real", "e", "--on", "mini"];
    let (code, out) = on("[target.mini\n", &real_e);
    assert_eq!(code, Some(2), "{out:#}");
    assert!(
        out["error"][0]["fault"]
            .as_str()
            .unwrap()
            .contains("targets.toml"),
        "{out:#}"
    );

    let repo = "repos = [\"github.com/o/r\"]\n";
    let here = format!("[target.mini]\nhost = \"{}\"\n{repo}", hostname());
    let (code, out) = on(&here, &real_e);
    assert_eq!(code, Some(0), "{out:#}");
    let record = std::fs::read_to_string(dir.join(".truefit/e.json")).unwrap();
    assert!(record.contains("\"target\": \"mini\""), "{record}");
    // A contract naming this host's target runs by `--real` alone.
    let toml = std::fs::read_to_string(dir.join("truefit.toml")).unwrap();
    let named = toml.replacen("name = \"e\"\n", "name = \"e\"\ntarget = \"mini\"\n", 1);
    std::fs::write(dir.join("truefit.toml"), named).unwrap();
    let (code, out) = on(&here, &["contract", "--real", "e"]);
    assert_eq!(code, Some(0), "{out:#}");
    std::fs::write(dir.join("truefit.toml"), toml).unwrap();
    let (code, out) = on(&here, &["contract", "--real", "--all", "--there"]);
    assert_eq!(code, Some(2), "an option is no name: {out:#}");
    let fault = out["error"][0]["fault"].as_str().unwrap();
    assert!(fault.contains("is not a contract command"), "{out:#}");
    let (code, out) = on(
        &format!("[target.mini]\nhost = \"elsewhere\"\n{repo}"),
        &real_e,
    );
    assert_eq!(code, Some(1), "{out:#}");
    assert!(
        out["standins"][0]["why"]
            .as_str()
            .unwrap()
            .contains("reached by no `via`"),
        "{out:#}"
    );
    let gone = format!("[target.mini]\nhost = \"x\"\nvia = [\"./no-such-via\"]\n{repo}");
    let (_, out) = on(&gone, &real_e);
    assert!(
        out["standins"][0]["why"]
            .as_str()
            .unwrap()
            .contains("cannot run `./no-such-via`"),
        "{out:#}"
    );

    let default = format!(
        "[target.mini]\nhost = \"{}\"\nvia = [\"{}\"]\n{repo}",
        hostname(),
        via.display()
    );
    let (code, out) = on(&default, &real_e);
    assert_eq!(code, Some(0), "truefit found on the PATH there: {out:#}");

    // There, `e` differs in one case and cannot run another; `other`'s real program is missing.
    let toml = BOUND
        .replace("[[standin]]\nname = \"other\"", "[[standin.case]]\nname = \"offline\"\nready = [\"false\"]\n\n[[standin]]\nname = \"other\"")
        .replace("real = [\"echo\"]", "real = [\"truefit-no-such-real\"]");
    std::fs::write(dir.join("truefit.toml"), toml).unwrap();
    std::fs::write(
        dir.join("tests/standins/fake-echo"),
        "#!/bin/sh\necho other\n",
    )
    .unwrap();
    let remote = format!(
        "[target.mini]\nhost = \"{}\"\nvia = [\"{}\"]\ntruefit = \"{bin}\"\n{repo}",
        hostname(),
        via.display()
    );
    let (code, out) = on(&remote, &["contract", "--real", "--on", "mini"]);
    assert_eq!(code, Some(1), "{out:#}");
    let e = &out["standins"][0];
    assert_eq!(e["result"], "fail", "{out:#}");
    assert_eq!(e["cases"][1]["result"], "not run");
    let differ: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join(".truefit/e.differ.json")).unwrap())
            .unwrap();
    assert_eq!(
        (&differ["differ"], &differ["target"]),
        (&serde_json::json!({"hi": ["stdout"]}), &"mini".into())
    );
    let other = &out["standins"][1];
    assert_eq!(other["result"], "not run", "{out:#}");
    assert!(
        other["why"]
            .as_str()
            .unwrap()
            .contains("`truefit-no-such-real` is not found here"),
        "{out:#}"
    );
}

/// A stand-in found through a declared path and a default one is one
/// stand-in: a wrapper's run naming it by its name alone registers it.
#[test]
fn a_stand_in_found_through_a_declared_and_a_default_path_counts_once() {
    let wrap =
        "#!/bin/sh\nd=$(dirname \"$0\"); shift; p=$1; shift; exec \"$d/../standins/$p\" \"$@\"\n";
    let toml = r#"[contract]
standins = ["crates/x/tests/standins/*"]
[[standin]]
name = "brew"
run = ["crates/x/tests/contract/read", "--standin", "brew"]
real = ["truefit-no-such-real-brew"]
faults = ["down"]
[[standin.case]]
name = "hello"
[[standin.case]]
name = "down"
fault = "down"
"#;
    let dir = project(
        "found-twice",
        &[
            ("crates/x/tests/standins/brew", STANDIN, true),
            ("crates/x/tests/contract/read", wrap, true),
        ],
        Some(toml),
    );
    let (_, out) = truefit_in(&dir, &["check"]);
    let s = &out["standins"];
    assert_eq!(
        (&s["found"], &s["registered"]),
        (&serde_json::json!(1), &serde_json::json!(1)),
        "{out:#}"
    );
    let kinds: Vec<&Value> = (out["failing"].as_array().into_iter().flatten())
        .map(|f| &f["kind"])
        .collect();
    for kind in ["no-contract", "outside-paths"] {
        assert!(!kinds.iter().any(|k| *k == kind), "{kind}: {out:#}");
    }
}

/// A stand-in under Swift's `Tests/` is found there on any disk, named as
/// the disk spells it, and is one stand-in whichever case `run` names it
/// by, as the disk compares paths.
#[test]
fn a_stand_in_under_swift_tests_is_found_and_covered_whichever_case_names_it() {
    let readme = ("README.md", "It never loses a job.\n", false);
    let case = |name: &str, at: &'static str, run: &str, contract: &str| {
        let toml = CHECKED.replace("tests/standins/demo\"]", &format!("{run}\"]"));
        let dir = project(name, &[(at, STANDIN, true), readme], None);
        std::fs::write(dir.join("truefit.toml"), format!("{contract}{toml}")).unwrap();
        (
            dir.join(run.to_lowercase()).is_file(),
            truefit_in(&dir, &["check"]),
        )
    };
    // On a case-insensitive disk (a Mac's) `tests/` reaches `Tests/` too,
    // and `tools/fakes/` the declared `Tools/Fakes`, which no path spells so.
    let (insensitive, _) = case(
        "swift-probe",
        "Tests/standins/demo",
        "tests/standins/demo",
        "",
    );
    let mut runs = vec![("Tests/standins/demo", "Tests/standins/demo", "")];
    if insensitive {
        runs.push(("Tests/standins/demo", "tests/standins/demo", ""));
        let declared = "[contract]\nstandins = [\"Tools/Fakes\"]\n";
        runs.push(("Tools/Fakes/demo", "tools/fakes/demo", declared));
    }
    for (at, run, contract) in runs {
        let (_, (code, out)) = case("swift-tests", at, run, contract);
        assert_eq!(code, Some(0), "{run}: {out:#}");
        let s = &out["standins"];
        assert_eq!(
            (&s["found"], &s["registered"]),
            (&serde_json::json!(1), &serde_json::json!(1)),
            "{run}: {out:#}"
        );
    }
    // A stand-in no contract names is reported once, as git tracks it.
    let files = [
        ("Tests/standins/demo", STANDIN, true),
        ("Tests/standins/other", STANDIN, true),
        readme,
    ];
    let toml = CHECKED.replace("\"tests/", "\"Tests/");
    let dir = project("swift-other", &files, Some(&toml));
    let (_, out) = truefit_in(&dir, &["check"]);
    assert_eq!(
        out["standins"]["unregistered"],
        serde_json::json!(["Tests/standins/other"]),
        "{out:#}"
    );
}
