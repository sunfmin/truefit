//! Globs in `truefit.toml`: which files a pattern names under the repo.

use std::path::Path;

/// The files `glob` names under `root`, relative to it and sorted: `*` and
/// `?` match within one path part, `**` any directories (none too); a
/// directory named stands for its files.
pub fn expand(root: &Path, glob: &str) -> Vec<String> {
    let mut paths = vec![String::new()];
    for part in glob.split('/').filter(|p| !p.is_empty() && *p != ".") {
        paths = paths
            .iter()
            .flat_map(|at| {
                if part == "**" {
                    return below(root, at);
                }
                let names = if part.contains(['*', '?']) {
                    entries(&root.join(at))
                        .into_iter()
                        .filter(|n| wild(part.as_bytes(), n.as_bytes()))
                        .filter(|n| !n.starts_with('.') || part.starts_with('.'))
                        .collect()
                } else {
                    vec![spelled(&root.join(at), part)]
                };
                names.into_iter().map(|n| join(at, &n)).collect()
            })
            .collect();
    }
    let mut files = Vec::new();
    for p in paths {
        if root.join(&p).is_dir() {
            files.extend(entries(&root.join(&p)).iter().map(|n| join(&p, n)));
        } else {
            files.push(p);
        }
    }
    files.retain(|f| root.join(f).is_file());
    files.sort();
    files.dedup();
    files
}

/// Whether `path`, which need not exist, is where `glob` looks: it matches, or
/// is under a directory that does.
pub fn covers(glob: &str, path: &str) -> bool {
    let under = format!("{}/*", glob.trim_end_matches('/'));
    wild(glob.as_bytes(), path.as_bytes()) || wild(under.as_bytes(), path.as_bytes())
}

/// `at` and every directory under it, but those named with a dot.
fn below(root: &Path, at: &str) -> Vec<String> {
    let mut dirs = vec![at.to_string()];
    for n in entries(&root.join(at)) {
        let p = join(at, &n);
        if !n.starts_with('.') && root.join(&p).is_dir() {
            dirs.extend(below(root, &p));
        }
    }
    dirs
}

/// `part` as the disk names it in `dir`: on a case-insensitive disk
/// `tests` reaches `Tests`, and is named as it is there (as git tracks it).
fn spelled(dir: &Path, part: &str) -> String {
    if !dir.join(part).exists() {
        return part.to_string();
    }
    // Two alike (`tests` and `Tests` on a case-sensitive disk): `part` is one.
    let mut alike = (entries(dir).into_iter()).filter(|n| n.eq_ignore_ascii_case(part));
    match (alike.next(), alike.next()) {
        (Some(n), None) => n,
        _ => part.to_string(),
    }
}

fn join(at: &str, name: &str) -> String {
    if at.is_empty() {
        name.to_string()
    } else {
        format!("{at}/{name}")
    }
}

pub fn entries(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| Some(e.ok()?.file_name().to_string_lossy().into_owned()))
        .collect()
}

/// Whether `name` matches `pattern`: `*` any run of bytes, `?` any one.
fn wild(pattern: &[u8], name: &[u8]) -> bool {
    match (pattern.first(), name.first()) {
        (None, None) => true,
        (Some(b'*'), _) => {
            wild(&pattern[1..], name) || (!name.is_empty() && wild(pattern, &name[1..]))
        }
        (Some(p), Some(n)) if *p == b'?' || p == n => wild(&pattern[1..], &name[1..]),
        _ => false,
    }
}
