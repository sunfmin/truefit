//! Where a covered function is in a file's text, and which lines a diff
//! changed: what tells `model::tasks` a change touched a model's code. It
//! knows no language: a definition is a line naming the function after a
//! keyword (`fn`, `def`, `function` ...) or as a macro's first argument
//! (`command!(Name, ...`), and it ends where its braces close,
//! at a `;` before any brace, or, without braces, before the next line
//! indented no deeper.

use regex_lite::Regex;

/// Lines `from..=to` of a file, counted from 1.
pub type Lines = (usize, usize);

/// The names a `covers` entry's `function` lists (`Type::method, other`,
/// each perhaps with a note in parentheses), or None: some part is no name
/// (prose), so the entry stands for its whole file.
pub fn names(function: &str) -> Option<Vec<String>> {
    let name = Regex::new(r"^[A-Za-z_]\w*(::[A-Za-z_]\w*)*$").unwrap();
    let bare = Regex::new(r"\([^)]*\)").unwrap().replace_all(function, "");
    let names: Vec<String> = bare.split(',').map(|p| p.trim().to_string()).collect();
    names.iter().all(|n| name.is_match(n)).then_some(names)
}

/// The lines of each definition of `name` in `text` (`Type::method`: the
/// methods within `Type`'s blocks, or anywhere when no block holds one).
pub fn spans(text: &str, name: &str) -> Vec<Lines> {
    let lines: Vec<&str> = text.lines().collect();
    let (owner, ident) = match name.rsplit_once("::") {
        Some((o, i)) => (o.rsplit("::").next(), i),
        None => (None, name),
    };
    let def = Regex::new(&format!(
        r"\b(fn|def|func|function|sub|proc|struct|enum|trait|class|interface|type|mod|module|const|static)\s+{ident}\b|\w!\(\s*{ident}\b"
    ))
    .unwrap();
    let all = definitions(&lines, &def, (1, lines.len()));
    let Some(owner) = owner else { return all };
    let block = Regex::new(&format!(
        r"\b(impl|class|struct|enum|trait|interface|mod|module|object)\b.*\b{owner}\b"
    ))
    .unwrap();
    let blocks = definitions(&lines, &block, (1, lines.len()));
    let within: Vec<Lines> = all
        .iter()
        .copied()
        .filter(|s| blocks.iter().any(|b| b.0 <= s.0 && s.0 <= b.1))
        .collect();
    if within.is_empty() { all } else { within }
}

/// Each definition whose first line matches `def` within lines `among`.
fn definitions(lines: &[&str], def: &Regex, among: Lines) -> Vec<Lines> {
    (among.0..=among.1.min(lines.len()))
        .filter(|&n| def.is_match(lines[n - 1]))
        .map(|n| (n, end(lines, n)))
        .collect()
}

/// The last line of the definition starting at line `start`.
fn end(lines: &[&str], start: usize) -> usize {
    let indent = |l: &str| l.len() - l.trim_start().len();
    let at = indent(lines[start - 1]);
    let mut depth = 0i64;
    let mut opened = false;
    let mut last = start;
    for (i, line) in lines.iter().enumerate().skip(start - 1) {
        let n = i + 1;
        let outer = n == start || indent(line) <= at;
        if !opened && n > start && !line.trim().is_empty() && outer && !line.contains('{') {
            return last;
        }
        if opened || outer {
            for c in line.chars() {
                depth += match c {
                    '{' => 1,
                    '}' => -1,
                    _ => 0,
                };
                opened |= c == '{';
            }
            if (opened && depth <= 0) || (!opened && line.trim_end().ends_with(';')) {
                return n;
            }
        }
        if !line.trim().is_empty() {
            last = n;
        }
    }
    last
}

/// The lines each hunk of `git diff -U0` changed: those it removed, as
/// lines of the old file, and those it added, as lines of the new.
pub fn hunks(diff: &str) -> Vec<(Option<Lines>, Option<Lines>)> {
    let head = Regex::new(r"(?m)^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@").unwrap();
    let range = |from: Option<regex_lite::Match>, count: Option<regex_lite::Match>| {
        let from: usize = from.map_or(0, |m| m.as_str().parse().unwrap_or(0));
        let count: usize = count.map_or(1, |m| m.as_str().parse().unwrap_or(1));
        (count > 0).then(|| (from, from + count - 1))
    };
    head.captures_iter(diff)
        .map(|c| (range(c.get(1), c.get(2)), range(c.get(3), c.get(4))))
        .collect()
}

/// Whether `lines` meets any of `spans`.
pub fn meets(lines: Option<Lines>, spans: &[Lines]) -> bool {
    lines.is_some_and(|(a, b)| spans.iter().any(|&(s, e)| a <= e && s <= b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_listed_names_and_prose_is_none() {
        assert_eq!(
            names("App::take_turn (EnqueueHeavy), Job::gate"),
            Some(vec!["App::take_turn".into(), "Job::gate".into()])
        );
        assert_eq!(names("applied_once"), Some(vec!["applied_once".into()]));
        assert_eq!(names("BEGIN: the step's \"apply m, ack\" branch"), None);
        assert_eq!(names(""), None);
    }

    #[test]
    fn a_span_ends_where_its_braces_close_or_its_indentation_does() {
        let rust = "struct A;\nimpl A {\n    fn next(\n        x: u8,\n    ) {\n        let y = x;\n    }\n}\nimpl B {\n    fn next() { b() }\n}\nimpl C { fn next() {} }\n";
        assert_eq!(spans(rust, "A::next"), vec![(3, 7)]);
        assert_eq!(spans(rust, "next"), vec![(3, 7), (10, 10), (12, 12)]);
        assert_eq!(spans(rust, "C::next"), vec![(12, 12)]);
        assert_eq!(spans(rust, "D::next"), vec![(3, 7), (10, 10), (12, 12)]);
        let python = "def f(x):\n    y = {1: 2}\n\n    return y\n\ndef g():\n    pass\n";
        assert_eq!(spans(python, "f"), vec![(1, 4)]);
        assert_eq!(spans(python, "g"), vec![(6, 7)]);
        assert_eq!(spans(python, "h"), vec![]);
        let made = "command!(Enqueue, |s| {\n    s.go()\n});\nfn other() {}\n";
        assert_eq!(spans(made, "Enqueue"), vec![(1, 3)]);
    }

    #[test]
    fn hunks_are_the_lines_removed_and_added() {
        let diff = "@@ -3 +3,2 @@\n-a\n+b\n+c\n@@ -9,2 +10,0 @@\n-d\n-e\n@@ -20,0 +21 @@\n+f\n";
        assert_eq!(
            hunks(diff),
            vec![
                (Some((3, 3)), Some((3, 4))),
                (Some((9, 10)), None),
                (None, Some((21, 21)))
            ]
        );
        assert!(meets(Some((5, 6)), &[(1, 5)]) && !meets(Some((6, 7)), &[(1, 5)]));
    }
}
