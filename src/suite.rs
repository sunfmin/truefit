//! The suite's tests, as `[promises] tests` lists them: where a promise's
//! `test <name>` check is looked for. The only command `truefit promise`
//! runs.

use crate::fault;
use serde_json::Value;
use std::path::Path;

/// The names a `test` check's argument gives: `a, b` is `a` and `b`.
pub fn names(arg: &str) -> Vec<&str> {
    arg.split(',').map(str::trim).collect()
}

/// The suite's listing, one test a line: `command` run by `sh -c` in `root`,
/// killed past `limit` seconds. A listing that cannot be had is a fault.
pub fn list(root: &Path, command: &str, limit: u64) -> Result<Vec<String>, Vec<Value>> {
    let argv = ["sh", "-c", command].map(String::from);
    let fix = "make `[promises] tests` a command that prints the suite's tests, one per line, within `tests_limit` seconds";
    match crate::host::quiet(root, &argv, limit) {
        Ok(Some((status, out))) if status.success() => Ok(String::from_utf8_lossy(&out)
            .lines()
            .map(String::from)
            .collect()),
        Ok(Some(_)) => Err(vec![fault(
            format!("`[promises] tests` `{command}` did not succeed"),
            fix,
        )]),
        Ok(None) => Err(vec![fault(
            "`sh` is not on PATH",
            "run truefit where `sh` is",
        )]),
        Err(e) => Err(vec![fault(format!("`[promises] tests`: {e}"), fix)]),
    }
}

/// Why the tests `arg` names are not all in `listed`, or None: each is.
/// `listed` None: no listing is declared.
pub fn unlisted(listed: Option<&[String]>, arg: &str) -> Option<String> {
    let Some(listed) = listed else {
        return Some(format!(
            "`test {arg}`: no `[promises] tests` lists the suite's tests, so truefit cannot see them"
        ));
    };
    let missing: Vec<String> = names(arg)
        .into_iter()
        .filter(|n| !listed.iter().any(|line| holds(line, n)))
        .map(|n| format!("`{n}`"))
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
    #[test]
    fn a_line_holds_a_name_it_ends_with_after_a_separator() {
        let cases = [
            ("cli::kept_once: test", "kept_once", true),
            ("kept_once", "kept_once", true),
            ("Suite.Case/test_two", "test_two", true),
            ("pkg.TestThree", "TestThree", true),
            ("cli::kept_once: test", "once", false),
            ("cli::kept_once_more: test", "kept_once", false),
            ("2 tests, 0 benchmarks", "benchmarks", false),
        ];
        for (line, name, holds) in cases {
            assert_eq!(super::holds(line, name), holds, "{line:?} holds {name:?}");
        }
    }
}
