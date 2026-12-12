//! Targets: the machines a contract's real run is verified on, named in the
//! repo by label only. How each is reached (its host name, the command that
//! runs a shell line there, the repos it may run) is the user's, in a file
//! outside every repo, so no login, host list or credential enters one.

use crate::fault;
use crate::host::{TimedOut, bounded, git};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// One target, as the user declares it.
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Target {
    /// What `hostname -s` answers there, checked on every run.
    pub host: String,
    /// The command that runs one shell command line there, given as its
    /// last word (`["ssh", "mini"]`); empty: the target is this host.
    #[serde(default)]
    via: Vec<String>,
    /// truefit there, which must be the same as here.
    #[serde(default = "default_truefit")]
    truefit: String,
    /// The repos it may run real runs of, by their origin
    /// (`github.com/owner/name`): no other repo's commands run there.
    #[serde(default)]
    repos: Vec<String>,
}

fn default_truefit() -> String {
    "truefit".into()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Targets {
    #[serde(default)]
    target: BTreeMap<String, Target>,
}

/// The user's targets file: `TRUEFIT_TARGETS`, else `truefit/targets.toml`
/// under `XDG_CONFIG_HOME` or `~/.config`.
pub fn file() -> PathBuf {
    if let Some(f) = std::env::var_os("TRUEFIT_TARGETS") {
        return f.into();
    }
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let home = std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config"));
    config
        .or(home)
        .unwrap_or_default()
        .join("truefit/targets.toml")
}

/// The target `name`, for a real run of the repo at `root`; Err: it is not
/// declared, or it does not list the repo. Nothing in the repo can make it.
pub fn find(root: &Path, name: &str) -> Result<Target, Vec<Value>> {
    let path = file();
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let mut targets: Targets = toml::from_str(&text).map_err(|e| {
        vec![fault(
            format!("{}: {}", path.display(), e.message()),
            "correct it as `truefit contract --help` declares a target",
        )]
    })?;
    let Some(target) = targets.target.remove(name) else {
        return Err(vec![fault(
            format!("no target `{name}` in {}", path.display()),
            format!(
                "declare [target.{name}] there, with its `host`, its `via` and this repo in its `repos` (`truefit contract --help`); never in the repo"
            ),
        )]);
    };
    let origin = origin(root);
    if !origin.as_ref().is_some_and(|o| target.repos.contains(o)) {
        return Err(vec![fault(
            format!(
                "target `{name}` does not list this repo ({}) in its `repos`",
                origin.as_deref().unwrap_or("no origin")
            ),
            format!(
                "add the repo's origin to [target.{name}] repos in {} if you trust its commands to run there",
                path.display()
            ),
        )]);
    }
    Ok(target)
}

/// The repo's origin as `host/owner/name`, or None: it has none.
fn origin(root: &Path) -> Option<String> {
    let url = git(root, &["remote", "get-url", "origin"])?;
    let url = url.trim().trim_end_matches('/').trim_end_matches(".git");
    let url = url.split_once("://").map_or(url, |(_, rest)| rest);
    let url = url.split_once('@').map_or(url, |(_, rest)| rest);
    Some(url.replacen(':', "/", 1))
}

/// What `hostname -s` answers on this host, in lower case.
pub fn here() -> String {
    let out = Command::new("hostname").arg("-s").output();
    let name = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    name.unwrap_or_default().trim().to_lowercase()
}

impl Target {
    /// Whether it is this host: it is reached by no `via`, and its `host` is here.
    pub fn is_here(&self) -> bool {
        self.via.is_empty() && self.host.to_lowercase() == here()
    }

    /// Whether it is reached from here through `via`.
    pub fn remote(&self) -> bool {
        !self.via.is_empty()
    }

    /// Why `answer`, the report of `truefit contract --real <name> --there` on it, is
    /// not the run asked for: it came from another host, another truefit, or
    /// other inputs than `digest`.
    pub fn refuse(&self, answer: &Value, digest: &str) -> Option<String> {
        let there = &answer["there"];
        let host = there["host"].as_str().unwrap_or("");
        let by = format!("truefit {}", env!("TRUEFIT_VERSION"));
        if host != self.host.to_lowercase() {
            Some(format!(
                "it answered from host `{host}`, not `{}`",
                self.host
            ))
        } else if there["by"] != by.as_str() {
            Some(format!(
                "{} ran it there, not {by}: install the same truefit on both",
                there["by"]
            ))
        } else if there["digest"] != digest {
            Some("the inputs there are not the ones here (their digests differ)".into())
        } else {
            None
        }
    }

    /// Runs `truefit contract --real <name> --there` on it, in a fresh
    /// directory holding `files` (relative to `root`) as they are here,
    /// removed after: its report of the stand-in, or why it could not be had. Past `limit`
    /// seconds it is killed; it never falls back to this host.
    pub fn run_there(
        &self,
        root: &Path,
        files: &[String],
        name: &str,
        limit: u64,
    ) -> Result<Value, String> {
        let tar = Command::new("tar")
            .arg("-cf")
            .arg("-")
            .args(files)
            .current_dir(root)
            .output()
            .map_err(|e| format!("cannot run tar: {e}"))?;
        if !tar.status.success() {
            return Err(format!(
                "tar cannot bundle the inputs: {}",
                last(&tar.stderr)
            ));
        }
        let line = format!(
            "d=$(mktemp -d) && trap 'rm -rf \"$d\"' EXIT && cd \"$d\" && tar -xf - && {} contract --real {} --there",
            quote(&self.truefit),
            quote(name)
        );
        let mut command = Command::new(&self.via[0]);
        command.args(&self.via[1..]).arg(line).current_dir(root);
        let out = bounded(&mut command, tar.stdout, Some(Duration::from_secs(limit)))
            .map_err(|TimedOut| {
                format!(
                    "`{}` passed [contract] real_limit ({limit} s) and was killed",
                    self.via.join(" ")
                )
            })?
            .map_err(|e| format!("cannot run `{}`: {e}", self.via[0]))?;
        serde_json::from_slice::<Value>(&out.stdout)
            .ok()
            .and_then(|a| a["standins"].get(0).cloned())
            .filter(|r| r["there"].is_object())
            .ok_or_else(|| {
                format!(
                    "`{}` answered no real run (exit {:?}): {}",
                    self.via.join(" "),
                    out.status.code(),
                    last(&out.stderr)
                )
            })
    }
}

/// `word` quoted for a POSIX shell.
fn quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', "'\\''"))
}

/// The last line of `bytes`.
fn last(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.trim().lines().last().unwrap_or("").to_string()
}
