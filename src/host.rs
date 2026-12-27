//! What every command reads and does on this host: its records under the repo
//! root, the programs it finds, git, and scratch directories.

use crate::fault;
use serde_json::Value;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration;

/// Writes `value` to `root/file`, or the fault that it cannot.
pub fn save(root: &Path, file: &str, value: &Value) -> Result<(), Vec<Value>> {
    write(root, file, value).map_err(|e| {
        vec![fault(
            format!("cannot write {file}: {e}"),
            "make .truefit/ a directory truefit can write",
        )]
    })
}

/// Writes `value` to `root/file`, making the directories it is in.
pub fn write(root: &Path, file: &str, value: &Value) -> std::io::Result<()> {
    let path = root.join(file);
    std::fs::create_dir_all(path.parent().unwrap_or(root))?;
    std::fs::write(root.join(file), format!("{value:#}\n"))
}

/// What `git <args>` prints, run in `root`, or None: it failed.
pub fn git(root: &Path, args: &[&str]) -> Option<String> {
    Command::new("git")
        .args(args)
        .current_dir(root)
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
}

/// The JSON record at `root/file`, or null: it is missing or no JSON.
pub fn read(root: &Path, file: &str) -> Value {
    std::fs::read_to_string(root.join(file))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null)
}

/// Where `program` is: relative to `root` when it names a path, else on PATH.
pub fn find(root: &Path, program: &str) -> Option<PathBuf> {
    if Path::new(program).components().count() > 1 || program.contains('/') {
        return resolve(root.join(program));
    }
    std::env::split_paths(&std::env::var_os("PATH")?).find_map(|d| resolve(d.join(program)))
}

fn resolve(path: PathBuf) -> Option<PathBuf> {
    #[cfg(windows)]
    if path.extension().is_none() && path.with_extension("exe").is_file() {
        return Some(path.with_extension("exe"));
    }
    path.is_file().then_some(path)
}

/// Native Windows cannot execute a shell script by its shebang.
pub fn program_command(program: &Path) -> Command {
    #[cfg(windows)]
    if let Some(sh) = shell(program) {
        let mut command = Command::new(sh);
        command.arg(program);
        return command;
    }
    Command::new(program)
}

#[cfg(windows)]
fn shell(path: &Path) -> Option<&'static str> {
    let mut line = String::new();
    BufReader::new(std::fs::File::open(path).ok()?.take(512))
        .read_line(&mut line)
        .ok()?;
    let mut words = line.strip_prefix("#!")?.split_whitespace();
    let mut name = words.next()?.rsplit('/').next()?;
    if name == "env" {
        name = words.next()?;
    }
    match name {
        "sh" => Some("sh"),
        "bash" => Some("bash"),
        _ => None,
    }
}

/// Whether the program at `path` can be started from `dir` with `paths` as
/// its PATH, read from the file and never by running it: it is there and, when
/// it has a `#!` line, it is executable and so is the interpreter named there,
/// `env`'s too (unless `env` has options other than -S). Err is why not. One
/// without a `#!` line may be no program but a module another one reads.
pub fn startable(path: &Path, dir: &Path, paths: Option<OsString>) -> Result<(), String> {
    if !path.is_file() {
        return Err("it is not found".into());
    }
    #[cfg(windows)]
    if let Some(sh) = shell(path) {
        return std::env::split_paths(&paths.unwrap_or_default())
            .any(|dir| resolve(dir.join(sh)).is_some())
            .then_some(())
            .ok_or_else(|| format!("cannot find {sh}.exe on PATH"));
    }
    let mut first = Vec::new();
    // One that cannot be read can still be started.
    let _ = std::fs::File::open(path)
        .and_then(|f| BufReader::new(f.take(1024)).read_until(b'\n', &mut first));
    let first = String::from_utf8_lossy(&first);
    let Some(line) = first.strip_prefix("#!") else {
        return Ok(());
    };
    if !executable(path) {
        return Err("it is not executable (`chmod +x` it)".into());
    }
    // Not split at a carriage return: the kernel reads it as the name's.
    let mut words = (line.trim_end_matches('\n').split([' ', '\t'])).filter(|w| !w.is_empty());
    let mut needs: Vec<&str> = words.next().into_iter().collect();
    if needs.iter().any(|w| w.ends_with("/env")) {
        let program = words.find(|w| *w != "-S" && !w.contains('='));
        needs.extend(program.filter(|w| !w.starts_with('-')));
    }
    let paths = paths.unwrap_or_default();
    let there = |w: &str| match w.contains('/') {
        true => executable(&dir.join(w)),
        false => std::env::split_paths(&paths).any(|d| executable(&dir.join(d).join(w))),
    };
    match needs.into_iter().find(|w| !there(w)) {
        Some(w) => Err(format!(
            "its interpreter `{w}` is not found or not executable"
        )),
        None => Ok(()),
    }
}

/// Whether `path` is a file someone may execute.
fn executable(path: &Path) -> bool {
    #[cfg(unix)]
    let may = |m: std::fs::Metadata| {
        std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o111 != 0
    };
    #[cfg(not(unix))]
    let may = |_: std::fs::Metadata| true;
    path.is_file() && path.metadata().is_ok_and(may)
}

/// A fresh directory of its own under the system temp dir (`$TMPDIR`),
/// removed when its guard drops: on every return, early ones too.
pub fn scratch() -> Result<Scratch, String> {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "truefit-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot make {}: {e}", dir.display()))?;
    Ok(Scratch(dir))
}

/// A directory [`scratch`] made; it goes, with all in it, as this drops.
pub struct Scratch(PathBuf);

impl std::ops::Deref for Scratch {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The SHA-256 of the file at `path`, in hex, or None: it cannot be read.
pub fn sha256(path: &Path) -> Option<String> {
    Some(digest(&std::fs::read(path).ok()?))
}

/// The SHA-256 of `bytes`, in hex.
pub fn digest(bytes: &[u8]) -> String {
    use sha2::Digest;
    let digest = sha2::Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// What `argv` did (its exit status, stdout and stderr), run in `root` to
/// read a fact, or None: it cannot run. Past `limit` seconds it is killed
/// with every process it started, and Err names it: a hung tool never hangs
/// truefit.
pub fn quiet(root: &Path, argv: &[String], limit: u64) -> Result<Option<Output>, String> {
    let Some(program) = argv.first().and_then(|p| find(root, p)) else {
        return Ok(None);
    };
    let mut command = program_command(&program);
    command.args(&argv[1..]).current_dir(root);
    match bounded(command, Vec::new(), Some(Duration::from_secs(limit))) {
        Ok(out) => Ok(out.ok()),
        Err(TimedOut) => Err(format!("`{}` timed out after {limit} s", argv.join(" "))),
    }
}

/// A run killed at its limit.
pub struct TimedOut;

/// Runs `command` fed `input`, in its own process group, and answers what it
/// did, or that it cannot start. Past `limit` it is killed with every process
/// it started: its output is lost and Err says so.
pub fn bounded(
    mut command: Command,
    input: Vec<u8>,
    limit: Option<Duration>,
) -> Result<std::io::Result<Output>, TimedOut> {
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // Its own process group, so a kill reaches the children it started too.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(windows)]
    let mut command = {
        let mut wrapped = process_wrap::std::CommandWrap::from(command);
        wrapped.wrap(process_wrap::std::JobObject);
        wrapped
    };
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => return Ok(Err(e)),
    };
    #[cfg(unix)]
    let pid = child.id();
    #[cfg(unix)]
    let mut stdin = child.stdin.take().unwrap();
    #[cfg(windows)]
    let mut stdin = child.stdin().take().unwrap();
    #[cfg(windows)]
    let job = (&*child as &dyn std::any::Any)
        .downcast_ref::<process_wrap::std::JobObjectChild>()
        .expect("the sole child wrapper is JobObject")
        .job_handle()
        .clone();
    // A program that does not read its stdin closes the pipe: not a fault.
    std::thread::spawn(move || stdin.write_all(&input));
    let (tx, rx) = std::sync::mpsc::channel();
    // Its output closes once it and every child holding it are done.
    std::thread::spawn(move || tx.send(child.wait_with_output()));
    let done = match limit {
        Some(limit) => rx.recv_timeout(limit).ok(),
        None => rx.recv().ok(),
    };
    done.ok_or_else(|| {
        // SAFETY: kill(2) on the process group it leads; it touches no memory.
        #[cfg(unix)]
        unsafe {
            libc::kill(-(pid as i32), libc::SIGKILL);
        }
        #[cfg(windows)]
        let _ = job.terminate(1);
        TimedOut
    })
}

/// The CPU time `child` itself has used so far, user and system, over all its
/// threads; or None: it cannot be read (it ended, say).
#[cfg(target_os = "macos")]
#[allow(deprecated)] // libc's Mach clock, rather than one more crate for one call.
pub fn cpu_time(child: &Child) -> Option<Duration> {
    // SAFETY: both calls only fill the structs they are given, each of the
    // type its flavor names; all zeroes is a value of both.
    let (used, base) = unsafe {
        let mut used: libc::rusage_info_v0 = std::mem::zeroed();
        let mut base: libc::mach_timebase_info = std::mem::zeroed();
        let read = libc::proc_pid_rusage(
            child.id() as i32,
            libc::RUSAGE_INFO_V0,
            (&raw mut used).cast(),
        );
        if read != 0 || libc::mach_timebase_info(&mut base) != 0 {
            return None;
        }
        (used, base)
    };
    // In ticks of the Mach clock: 125/3 ns each on Apple silicon.
    let ticks = u128::from(used.ri_user_time + used.ri_system_time);
    let nanos = ticks * u128::from(base.numer) / u128::from(base.denom);
    Some(Duration::from_nanos(nanos as u64))
}

#[cfg(target_os = "linux")]
pub fn cpu_time(child: &Child) -> Option<Duration> {
    // SAFETY: both calls only fill the clock id and the time they are given.
    let used = unsafe {
        let (mut clock, mut used) = (0, std::mem::zeroed::<libc::timespec>());
        if libc::clock_getcpuclockid(child.id() as i32, &mut clock) != 0
            || libc::clock_gettime(clock, &mut used) != 0
        {
            return None;
        }
        used
    };
    Some(Duration::new(used.tv_sec as u64, used.tv_nsec as u32))
}

#[cfg(windows)]
pub fn cpu_time(child: &Child) -> Option<Duration> {
    use windows::Win32::Foundation::{FILETIME, HANDLE};
    let handle = HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(child));
    let [mut made, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: `child` holds its handle open; the call only fills the times.
    unsafe {
        windows::Win32::System::Threading::GetProcessTimes(
            handle,
            &mut made,
            &mut ended,
            &mut kernel,
            &mut user,
        )
    }
    .ok()?;
    // In units of 100 ns.
    let units = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    Some(Duration::from_nanos((units(kernel) + units(user)) * 100))
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn windows_programs_and_bounded_commands() {
        use super::*;
        let tmp = scratch().unwrap();
        let cmd = find(&tmp, "cmd").unwrap();
        assert!(cmd.ends_with("cmd.exe"));
        let mut program = Command::new(cmd);
        program.args(["/d", "/c", "ping -n 15 127.0.0.1 >nul"]);
        let t = std::time::Instant::now();
        assert!(bounded(program, vec![], Some(Duration::from_millis(200))).is_err());
        assert!(t.elapsed() < Duration::from_secs(8));
    }
    #[test]
    fn a_scratch_dir_goes_with_all_in_it_as_it_drops() {
        let work = super::scratch().unwrap();
        let dir = work.to_path_buf();
        std::fs::create_dir_all(dir.join("a/b")).unwrap();
        std::fs::write(dir.join("a/b/c"), "x").unwrap();
        drop(work);
        assert!(!dir.exists(), "{} is left behind", dir.display());
    }
}
