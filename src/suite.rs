//! The suite's tests, as `[promises] tests` lists them: where a promise's
//! `test <name>` check is looked for. The only command `truefit promise`
//! runs.

use crate::fault;
use serde_json::Value;
use std::path::Path;

/// The tests a `test` check's argument names, each with whether `listed`
/// lists it. A test's name may hold commas, so from the left each is the
/// longest run of comma-separated pieces that is a listed test's name, or,
/// where none is, one piece: `a, b` is `a` and `b` unless a test is `a, b`.
pub fn names<'a>(listed: &str, arg: &'a str) -> Vec<(&'a str, bool)> {
    let mut names = Vec::new();
    let mut rest = Some(arg);
    while let Some(from) = rest {
        let commas = from.match_indices(',').map(|(i, _)| i);
        let run = commas.chain([from.len()]).rev().find(|&end| {
            let name = from[..end].trim();
            listed.lines().any(|line| holds(line, name))
        });
        let end = run.or(from.find(',')).unwrap_or(from.len());
        names.push((from[..end].trim(), run.is_some()));
        rest = from.get(end + 1..);
    }
    names
}

/// The suite's listing, one test a line: `command` run by `sh -c` in `root`,
/// killed past `limit` seconds. A listing that cannot be had is a fault; one
/// that fails names its exit code and the last `STDERR_TAIL` lines of its
/// stderr, where the cause (a build that broke) is.
pub fn list(root: &Path, command: &str, limit: u64) -> Result<String, Vec<Value>> {
    let argv = ["sh", "-c", command].map(String::from);
    let why = match crate::host::quiet(root, &argv, limit) {
        Ok(Some(out)) if out.status.success() => {
            return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
        }
        Ok(Some(out)) => failed(command, out.status.code(), &out.stderr),
        Ok(None) => format!("`{command}` cannot run here"),
        Err(e) => e,
    };
    Err(vec![fault(
        format!("`[promises] tests`: {why}"),
        "make `[promises] tests` a command that prints the suite's tests, one per line, within `tests_limit` seconds",
    )])
}

/// The most lines of a failed listing's stderr its fault holds.
const STDERR_TAIL: usize = 20;

/// Why the listing `command` failed: its exit code (`code` None: killed by
/// a signal) and the end of its `stderr`.
fn failed(command: &str, code: Option<i32>, stderr: &[u8]) -> String {
    let exited = code.map_or("was killed by a signal".into(), |c| format!("exited {c}"));
    let stderr = String::from_utf8_lossy(stderr);
    let lines: Vec<&str> = stderr.trim_end().lines().collect();
    let tail = lines[lines.len().saturating_sub(STDERR_TAIL)..].join("\n");
    if tail.trim().is_empty() {
        format!("`{command}` {exited}, printing nothing on stderr")
    } else {
        format!("`{command}` {exited}; its stderr ends:\n{tail}")
    }
}

/// Why the tests `arg` names are not all in `listed`, or None: each is.
/// `listed` None: no listing is declared.
pub fn unlisted(listed: Option<&str>, arg: &str) -> Option<String> {
    let Some(listed) = listed else {
        return Some(format!(
            "`test {arg}`: no `[promises] tests` lists the suite's tests, so truefit cannot see them"
        ));
    };
    let missing: Vec<String> = names(listed, arg)
        .iter()
        .filter(|(_, found)| !found)
        .map(|(n, _)| format!("`{n}`"))
        .collect();
    (!missing.is_empty()).then(|| {
        format!(
            "`test {arg}`: the suite lists no test {}",
            missing.join(", ")
        )
    })
}

/// Whether a listed line is the test `name`'s: it ends with the name, after
/// `::`, `/` or `.`, or is it; cargo's `: test` or `: bench` after it aside.
fn holds(line: &str, name: &str) -> bool {
    let line = line.trim();
    let line = line
        .strip_suffix(": test")
        .or_else(|| line.strip_suffix(": bench"))
        .unwrap_or(line);
    line.strip_suffix(name).is_some_and(|rest| {
        rest.is_empty() || rest.ends_with("::") || rest.ends_with('/') || rest.ends_with('.')
    })
}

#[cfg(test)]
mod tests {
    /// The suite lists `a`, `b`, `TestThree`, `kept_once_more` and one test
    /// with two commas in its name; its count line is no test.
    #[test]
    fn a_test_is_listed_by_its_whole_name_after_a_separator_commas_and_all() {
        let listed = "cli::a: test\nb\npkg.TestThree\ncli::kept_once_more: test\npkg/raises it, last, keeping the rest\n2 tests, 0 benchmarks\n";
        let cases = [
            ("raises it, last, keeping the rest", None),
            ("a, b", None),
            ("a,b", None),
            ("a, raises it, last, keeping the rest", None),
            ("raises it, last, keeping the rest, b", None),
            ("TestThree", None),
            ("once_more", Some("`once_more`")),
            ("kept_once", Some("`kept_once`")),
            ("benchmarks", Some("`benchmarks`")),
            ("a, c", Some("`c`")),
            ("raises it, first", Some("`raises it`, `first`")),
        ];
        for (arg, missing) in cases {
            let why = missing.map(|m| format!("`test {arg}`: the suite lists no test {m}"));
            assert_eq!(super::unlisted(Some(listed), arg), why, "{arg:?}");
        }
    }

    /// A failed listing's fault holds its exit code and only the last
    /// `STDERR_TAIL` lines of its stderr.
    #[test]
    fn a_failed_listing_says_its_exit_code_and_the_end_of_its_stderr() {
        let long: String = (1..=25).map(|i| format!("line {i}\n")).collect();
        let tail: Vec<String> = (6..=25).map(|i| format!("line {i}")).collect();
        let cases = [
            (
                Some(3),
                "build broke\n",
                "`t` exited 3; its stderr ends:\nbuild broke".to_string(),
            ),
            (
                Some(1),
                " \n",
                "`t` exited 1, printing nothing on stderr".to_string(),
            ),
            (
                None,
                "",
                "`t` was killed by a signal, printing nothing on stderr".to_string(),
            ),
            (
                Some(2),
                &long,
                format!("`t` exited 2; its stderr ends:\n{}", tail.join("\n")),
            ),
        ];
        for (code, stderr, want) in cases {
            assert_eq!(
                super::failed("t", code, stderr.as_bytes()),
                want,
                "{stderr:?}"
            );
        }
        // `check --help` and `promise --help` say the bound as it is.
        let says = format!("last {} lines of", super::STDERR_TAIL);
        let manual = include_str!("manual.md")
            .replace("\n  ", " ")
            .replace('\n', " ");
        assert_eq!(manual.matches(&says).count(), 2, "{says}");
    }
}
