//! One foreground watcher per explicit Git worktree. No WebView, tray, scheduler
//! or global watch list. The agent owns the watch command for the edit session.
use super::*;
use std::io::ErrorKind;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::mpsc;

const SOCKET: &str = "auto-git-agent.sock";
const USAGE: &str = "auto-git-agent watch REPO [--only RELATIVE_PATH]... [--message SUMMARY] [--idle SECONDS]\nauto-git-agent status|flush|stop REPO\nauto-git-agent list";
const DEBOUNCE: Duration = Duration::from_millis(1800);
const TICK: Duration = Duration::from_millis(150);

pub(super) fn dispatch() -> Option<CommandResult<()>> {
    let mut args = std::env::args();
    let program = args.next()?;
    let mut rest = args.peekable();
    if rest.peek().map(String::as_str) == Some("--headless") {
        rest.next();
    } else if Path::new(&program).file_name()?.to_str()? != "auto-git-agent" {
        return None;
    }
    Some(run(rest.collect()).map_err(|e| e.to_string()))
}

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn owner() -> String {
    ["AUTO_GIT_SESSION", "CODEX_THREAD_ID", "CODEX_SESSION_ID"]
        .into_iter()
        .find_map(|k| std::env::var(k).ok().filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "terminal".into())
}

fn run(args: Vec<String>) -> Result<()> {
    if args.is_empty() || matches!(args[0].as_str(), "--help" | "-h") {
        println!("{USAGE}");
        return Ok(());
    }
    if args == ["list"] {
        println!("{}", serde_json::to_string(&sessions::list()?)?);
        return Ok(());
    }
    if args.len() < 2 {
        return Err(USAGE.into());
    }
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
    ] {
        if std::env::var_os(name).is_some() {
            return Err(format!("Unset {name} to work on an explicit repository.").into());
        }
    }
    let repo = fs::canonicalize(&args[1])?;
    let root = repo.to_str().ok_or("Expected a UTF-8 repository path")?;
    if !repo.join(".git").exists()
        || Path::new(run_git(root, &["rev-parse", "--show-toplevel"])?.trim_end_matches('\n'))
            != repo
    {
        return Err("Supply the Git worktree root.".into());
    }
    // A relative socket avoids the macOS Unix socket path limit for deep repos.
    std::env::set_current_dir(git_dir_path(root)?)?;
    match args[0].as_str() {
        "watch" => Session::start(root, &args[2..]),
        action @ ("status" | "flush" | "stop") if args.len() == 2 => control(root, action),
        _ => Err(USAGE.into()),
    }
}

// Read only enough of the desktop state to avoid competing with its watcher.
// A saved monitoring flag by itself does not mean the desktop app is running.
fn saved_monitoring(repo: &str) -> Result<Option<bool>> {
    let source = match fs::read(store_path()) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    let config: StoreData = serde_json::from_slice(&source)?;
    Ok(config
        .folders
        .iter()
        .find(|f| repo_key(&f.path) == repo)
        .map(|f| f.monitoring))
}

fn desktop_state(repo: &str) -> Result<&'static str> {
    match saved_monitoring(repo)? {
        None => return Ok("inactive"),
        Some(false) => return Ok("paused"),
        Some(true) => (),
    }

    let list = Command::new("/bin/ps")
        .args(["-ax", "-o", "pid=,comm="])
        .output()?;
    if !list.status.success() {
        return Err("Cannot check for the desktop app.".into());
    }
    let running = String::from_utf8_lossy(&list.stdout).lines().any(|line| {
        let Some((pid, name)) = line.trim().split_once(char::is_whitespace) else {
            return false;
        };
        if pid.parse::<u32>().ok() == Some(std::process::id())
            || Path::new(name.trim())
                .file_name()
                .is_none_or(|s| s != "auto-git")
        {
            return false;
        }
        // The same executable can be invoked in either mode.
        Command::new("/bin/ps")
            .args(["-p", pid, "-o", "args="])
            .output()
            .map_or(true, |o| {
                !String::from_utf8_lossy(&o.stdout)
                    .split_whitespace()
                    .any(|arg| arg == "--headless")
            })
    });
    Ok(if running { "desktop" } else { "inactive" })
}

fn control(repo: &str, action: &str) -> Result<()> {
    let mut connection = match UnixStream::connect(SOCKET) {
        Ok(stream) => stream,
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => {
            if action == "flush" {
                return Err("No active agent watcher.".into());
            }
            let state = desktop_state(repo)?;
            println!("{}", json!({"repo":repo,"state":state}));
            return Ok(());
        }
        Err(e) => return Err(e.into()),
    };
    connection.set_read_timeout(Some(Duration::from_secs(30)))?;
    writeln!(connection, "{}", json!({"action":action,"owner":owner()}))?;
    let mut response = String::new();
    BufReader::new(connection).read_line(&mut response)?;
    let value: Value = serde_json::from_str(&response)?;
    if let Some(message) = value["error"].as_str() {
        return Err(message.to_string().into());
    }
    println!("{value}");
    Ok(())
}

struct SocketGuard;
impl Drop for SocketGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(SOCKET);
    }
}

struct Session<'a> {
    root: &'a str,
    initial: HashSet<String>,
    existing: Vec<PathBuf>,
    only: Vec<PathBuf>,
    summary: Option<&'a str>,
    expected: RepoSnapshot,
    activity: sessions::Publisher,
}

fn changes(repo: &str) -> Result<Vec<String>> {
    // Separate both halves of a rename so a pre-existing edit never gets
    // pulled into a commit via rename detection or a directory-level event.
    let raw = run_git(
        repo,
        &[
            "status",
            "--porcelain=v1",
            "--no-renames",
            "-z",
            "--untracked-files=all",
        ],
    )?;
    if raw.contains('\u{fffd}') {
        return Err("Non-UTF-8 Git path. Review manually.".into());
    }
    let mut paths = Vec::new();
    for row in raw.split('\0').filter(|s| !s.is_empty()) {
        let path = row.get(3..).ok_or("Unexpected Git status record")?;
        if !row.starts_with(' ') && !row.starts_with("?? ") {
            return Err("The index has staged work. Leaving it untouched.".into());
        }
        paths.push(path.to_string());
    }
    Ok(paths)
}

fn excluded(path: &Path) -> bool {
    path.components().any(|c| {
        let file = c.as_os_str().to_string_lossy().to_ascii_lowercase();
        matches!(
            file.as_str(),
            "auth.json"
                | "credentials.json"
                | "secrets.json"
                | "tokens.json"
                | "id_rsa"
                | "id_ed25519"
                | ".npmrc"
                | ".netrc"
                | ".env"
                | ".secrets"
                | ".ssh"
                | ".aws"
                | ".venv"
                | "venv"
                | "node_modules"
                | "target"
                | "__pycache__"
                | "build"
                | "dist"
                | "dist-tauri"
        ) || file.starts_with(".env.") && file != ".env.example"
            || [".pem", ".key", ".p12", ".pfx", ".sqlite", ".sqlite3", ".db"]
                .iter()
                .any(|s| file.ends_with(s))
    })
}

impl<'a> Session<'a> {
    fn start(root: &'a str, args: &'a [String]) -> Result<()> {
        let mut idle = Duration::from_secs(600);
        let mut only = Vec::new();
        let mut summary = None;
        for pair in args.chunks(2) {
            let value = pair.get(1).ok_or(USAGE)?;
            match pair[0].as_str() {
                "--idle" => {
                    let seconds = value.parse::<u64>()?;
                    if !(1..=3600).contains(&seconds) {
                        return Err("Idle timeout must be 1–3600 seconds.".into());
                    }
                    idle = Duration::from_secs(seconds);
                }
                "--only" => {
                    let p = PathBuf::from(value);
                    if p.as_os_str().is_empty()
                        || !p
                            .components()
                            .all(|c| matches!(c, std::path::Component::Normal(_)))
                    {
                        return Err(
                            "Use repository-relative files or directories for --only.".into()
                        );
                    }
                    only.push(p);
                }
                "--message" if !value.trim().is_empty() => summary = Some(value.as_str()),
                _ => return Err(USAGE.into()),
            }
        }
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open("auto-git-agent.lock")?;
        lock.try_lock()
            .map_err(|_| "Another agent is already watching this worktree.")?;
        if desktop_state(root)? != "inactive" {
            return Err("This repository is monitored or explicitly paused in Auto-Git.".into());
        }
        let expected = safe_repo_snapshot(root, false)?;
        let initial: HashSet<_> = changes(root)?.into_iter().collect();
        let existing = initial
            .iter()
            .map(|s| Path::new(root).join(s))
            .filter(|p| fs::symlink_metadata(p).is_ok())
            .collect();
        let activity =
            sessions::Publisher::start(root, summary, &only, initial.len(), &expected.head, idle)?;
        let mut session = Session {
            root,
            initial,
            existing,
            only,
            summary,
            expected,
            activity,
        };
        if let Ok(meta) = fs::symlink_metadata(SOCKET) {
            if !meta.file_type().is_socket() {
                return Err("Control path is occupied.".into());
            }
            fs::remove_file(SOCKET)?;
        }
        let socket = UnixListener::bind(SOCKET)?;
        let _cleanup = SocketGuard;
        fs::set_permissions(SOCKET, fs::Permissions::from_mode(0o600))?;
        socket.set_nonblocking(true)?;
        session.monitor(socket, idle)
    }

    fn eligible(&self, name: &str) -> bool {
        let path = Path::new(name);
        if self.initial.contains(name)
            || excluded(path)
            || (!self.only.is_empty() && !self.only.iter().any(|prefix| path.starts_with(prefix)))
        {
            return false;
        }
        let file = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let manifest = matches!(
            file,
            "package-lock.json" | "pnpm-lock.yaml" | "yarn.lock" | "composer.lock" | ".env.example"
        );
        static IGNORES: std::sync::LazyLock<GlobSet> = std::sync::LazyLock::new(ignored_globset);
        !path
            .ancestors()
            .filter(|p| !p.as_os_str().is_empty())
            .any(|p| {
                !(p == path && manifest)
                    && (IGNORES.is_match(p)
                        || p.file_name()
                            .is_some_and(|s| IGNORES.is_match(Path::new(s))))
            })
    }

    // Stage against a private index under Git's exclusive index lock. A hook
    // rejecting a commit must never strand staged changes in the real index.
    fn commit(&mut self, paths: &[String]) -> Result<()> {
        let dir = git_dir_path(self.root)?;
        if dir.canonicalize()? != std::env::current_dir()? {
            return Err("The repository directory changed. Restart the watch.".into());
        }
        let index = dir.join("index");
        let lock = tempfile::Builder::new()
            .prefix("index.lock")
            .rand_bytes(0)
            .tempfile_in(&dir)
            .map_err(|e| format!("Cannot lock the Git index: {e}"))?;
        if run_git(self.root, &["diff", "--cached", "--quiet"]).is_err() {
            return Err("Index changed before commit. Review staged work.".into());
        }
        let env = HashMap::from([(
            "GIT_INDEX_FILE".to_owned(),
            lock.path()
                .to_str()
                .ok_or("Non-UTF-8 Git directory")?
                .to_owned(),
        )]);
        let isolated = |args: &[String]| run_git_owned(self.root, args, Some(&env), None);
        if index.exists() {
            fs::copy(&index, lock.path())?;
        } else {
            isolated(&["read-tree".into(), "HEAD".into()])?;
        }
        let mut add = vec![
            "--literal-pathspecs".into(),
            "add".into(),
            "-A".into(),
            "--".into(),
        ];
        add.extend_from_slice(paths);
        isolated(&add)?;
        let raw = isolated(&[
            "diff".into(),
            "--cached".into(),
            "--name-only".into(),
            "--no-renames".into(),
            "-z".into(),
        ])?;
        let staged: Vec<&str> = raw.split_terminator('\0').collect();
        if staged.is_empty() {
            return Ok(());
        }
        if staged.iter().any(|name| !paths.iter().any(|p| p == name)) {
            return Err("Refused changes outside the selected files.".into());
        }
        self.check_head()?;
        let title = self.summary.unwrap_or("auto-git:");
        let body = staged
            .iter()
            .map(|p| format!("[change] {p}"))
            .collect::<Vec<_>>()
            .join("\n");
        isolated(&["commit".into(), "-m".into(), format!("{title}\n\n{body}")])
            .map_err(|e| format!("Git commit failed. Check local hooks and identity. {e}"))?;
        lock.persist(&index)?;
        self.expected.head = run_git(self.root, &["rev-parse", "HEAD"])?
            .trim()
            .to_owned();
        self.activity.record.commits += 1;
        self.activity.record.head.clone_from(&self.expected.head);
        self.activity.record.latest_paths = staged.iter().map(|p| p.to_string()).collect();
        self.activity.publish("watching");
        println!(
            "{}",
            json!({"event":"commit","head":self.expected.head,"paths":staged})
        );
        Ok(())
    }

    fn check_head(&self) -> Result<()> {
        let now = safe_repo_snapshot(self.root, false)?;
        if now.head != self.expected.head || now.branch_ref != self.expected.branch_ref {
            return Err(
                "Branch or HEAD changed outside this session. Review before restarting.".into(),
            );
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        // The desktop shares our worktree lock and defers until we release it.
        if saved_monitoring(self.root)? == Some(false) {
            return Err("Desktop monitoring paused. Ending this watch.".into());
        }
        self.check_head()?;
        let paths: Vec<_> = changes(self.root)?
            .into_iter()
            .filter(|s| self.eligible(s))
            .collect();
        if paths.is_empty() {
            return Ok(());
        }
        if self
            .existing
            .iter()
            .any(|path| fs::symlink_metadata(path).is_err())
        {
            return Err(
                "A pre-existing change moved or disappeared. Review before restarting.".into(),
            );
        }
        if paths
            .iter()
            .any(|name| Path::new(self.root).join(name).is_dir())
        {
            return Err(
                "A file became a directory or nested repo. Review before restarting.".into(),
            );
        }
        self.commit(&paths)
    }

    fn report(&self, state: &str) -> Value {
        let mut record = json!(self.activity.record);
        record["state"] = json!(state);
        record
    }

    fn request(&mut self, stream: &mut UnixStream) -> Result<(bool, Value)> {
        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
        let mut raw = String::new();
        BufReader::new(stream.take(8192)).read_line(&mut raw)?;
        let request: Value = serde_json::from_str(&raw)?;
        let mine = request["owner"] == owner();
        match request["action"].as_str() {
            Some("status") => {
                let mut status = self.report("watching");
                status["owned"] = json!(mine);
                Ok((false, status))
            }
            Some(action @ ("flush" | "stop")) if mine => {
                self.flush()?;
                let stop = action == "stop";
                if stop {
                    self.activity.publish("stopped");
                }
                Ok((stop, self.report(if stop { "stopped" } else { "watching" })))
            }
            _ => Ok((
                false,
                json!({"error":"This watch belongs to another session."}),
            )),
        }
    }

    fn monitor(&mut self, socket: UnixListener, idle: Duration) -> Result<()> {
        let (send, receive) = mpsc::sync_channel(1);
        let git = Path::new(self.root).join(".git");
        let mut watcher = RecommendedWatcher::new(
            move |event: notify::Result<notify::Event>| {
                if event.is_ok_and(|e| e.paths.iter().any(|p| !p.starts_with(&git))) {
                    let _ = send.try_send(());
                }
            },
            NotifyConfig::default(),
        )?;
        watcher.watch(Path::new(self.root), RecursiveMode::Recursive)?;
        println!("{}", self.report("watching"));
        let mut deadline = Instant::now() + idle;
        let mut due = None;
        loop {
            let before = self.activity.record.commits;
            match socket.accept() {
                Ok((mut stream, _)) => match self.request(&mut stream) {
                    Ok((stop, response)) => {
                        let _ = writeln!(stream, "{response}");
                        if stop {
                            return Ok(());
                        }
                    }
                    Err(e) => {
                        let _ = writeln!(stream, "{}", json!({"error":e.to_string()}));
                        return Err(e);
                    }
                },
                Err(e) if e.kind() == ErrorKind::WouldBlock => (),
                Err(e) => return Err(e.into()),
            }
            if receive.recv_timeout(TICK).is_ok() {
                due = Some(Instant::now() + DEBOUNCE);
            }
            if due.is_some_and(|t| Instant::now() >= t) {
                self.flush()?;
                due = None;
            }
            if before != self.activity.record.commits {
                deadline = Instant::now() + idle;
            }
            if Instant::now() >= deadline {
                self.flush()?;
                if before != self.activity.record.commits {
                    deadline = Instant::now() + idle;
                    continue;
                }
                self.activity.publish("expired");
                println!("{}", self.report("expired"));
                return Ok(());
            }
        }
    }
}
