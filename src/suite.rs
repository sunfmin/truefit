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
/// killed past `limit` seconds. A listing that cannot be had is a fault.
pub fn list(root: &Path, command: &str, limit: u64) -> Result<String, Vec<Value>> {
    let argv = ["sh", "-c", command].map(String::from);
    let why = match crate::host::quiet(root, &argv, limit) {
        Ok(Some((status, out))) if status.success() => {
            return Ok(String::from_utf8_lossy(&out).into_owned());
        }
        Ok(_) => format!("`{command}` did not succeed"),
        Err(e) => e,
    };
    Err(vec![fault(
        format!("`[promises] tests`: {why}"),
        "make `[promises] tests` a command that prints the suite's tests, one per line, within `tests_limit` seconds",
    )])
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
}
