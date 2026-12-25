//! Agent activity lives separately from the desktop watch list. Each writer
//! owns one record, so concurrent agents never overwrite each other's updates.
use super::*;
use std::io::{self, ErrorKind};
use std::sync::{Arc, LazyLock, Weak};

const RECENT_LIMIT: usize = 20;
const PAGE: usize = 20;
pub const BUSY: &str = "Another Auto-Git watcher owns this worktree. Wait for it to finish.";

// A desktop watcher and its own short-lived operations share one OS lock.
// Agents (including pre-1.1 agents) already hold this lock throughout a watch.
#[derive(Debug)]
pub struct DesktopLock(fs::File);

impl Drop for DesktopLock {
    fn drop(&mut self) {
        // Release immediately, including when a concurrently spawned child still
        // has a copy of the descriptor between fork and exec.
        let _ = self.0.unlock();
    }
}

pub type Lease = Arc<DesktopLock>;
pub fn desktop_lease(root: &str) -> CommandResult<Lease> {
    static LEASES: LazyLock<Mutex<HashMap<PathBuf, Weak<DesktopLock>>>> =
        LazyLock::new(Mutex::default);
    let dot = Path::new(root).join(".git");
    let dir = if dot.is_dir() {
        dot
    } else {
        git_dir_path(root)?
    };
    let key = dir
        .canonicalize()
        .map_err(|e| e.to_string())?
        .join("auto-git-agent.lock");
    let mut leases = LEASES.lock().map_err(|e| e.to_string())?;
    if let Some(held) = leases.get(&key).and_then(Weak::upgrade) {
        return Ok(held);
    }
    leases.retain(|_, v| v.strong_count() > 0);
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&key)
        .map_err(|e| e.to_string())?;
    match file.try_lock() {
        Ok(()) => (),
        Err(fs::TryLockError::WouldBlock) => return Err(BUSY.into()),
        Err(fs::TryLockError::Error(e)) => return Err(e.to_string()),
    }
    let file = Arc::new(DesktopLock(file));
    leases.insert(key, Arc::downgrade(&file));
    Ok(file)
}

// Keep the first page of activity available when the volume is offline or
// a desktop app needs a separate macOS grant to open the worktree.
#[derive(Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ActivityCommit {
    hash: String,
    date: i64,
    paths: Vec<String>,
    file_count: usize,
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub id: String,
    pub repo: String,
    pub state: String,
    pub summary: String,
    pub only: Vec<PathBuf>,
    pub started_at: i64,
    pub updated_at: i64,
    pub idle_seconds: u64,
    pub preexisting: usize,
    pub commits: usize,
    pub head: String,
    pub latest_paths: Vec<String>,
    #[serde(default)]
    agent_commits: Vec<ActivityCommit>,
}

fn directory() -> PathBuf {
    store_path().with_file_name("agent-sessions")
}

fn load(dir: &Path) -> io::Result<Vec<Record>> {
    let files = match fs::read_dir(dir) {
        Ok(files) => files,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut entries = Vec::new();
    for file in files.flatten() {
        let path = file.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json")
            || !file.file_type().is_ok_and(|t| t.is_file())
        {
            continue;
        }
        let Ok(raw) = fs::read(&path) else { continue };
        let Ok(mut entry) = serde_json::from_slice::<Record>(&raw) else {
            continue;
        };
        if path.file_stem() != Some(entry.id.as_ref()) || !valid_hash(&entry.head) {
            continue;
        }
        if entry.state == "watching" {
            let alive = fs::File::open(path.with_extension("live")).is_ok_and(|file| {
                matches!(file.try_lock_shared(), Err(fs::TryLockError::WouldBlock))
            });
            if !alive {
                // A normal stop publishes the final snapshot before releasing the lease.
                // Re-read if it raced this lookup. A crash leaves an unlocked lease.
                if let Ok(new) = fs::read(&path) {
                    if new != raw {
                        if let Ok(final_record) = serde_json::from_slice::<Record>(&new) {
                            if final_record.id == entry.id && valid_hash(&final_record.head) {
                                entry = final_record;
                            }
                        }
                    }
                }
                if entry.state == "watching" {
                    entry.state = "interrupted".to_owned();
                }
            }
        }
        entries.push(entry);
    }
    entries.sort_by(|a, b| {
        (b.state == "watching", b.updated_at, &b.id).cmp(&(
            a.state == "watching",
            a.updated_at,
            &a.id,
        ))
    });
    Ok(entries)
}

fn prune(dir: &Path) {
    if let Ok(records) = load(dir) {
        for r in records
            .iter()
            .filter(|r| r.state != "watching")
            .skip(RECENT_LIMIT)
        {
            for ext in ["json", "live"] {
                let _ = fs::remove_file(dir.join(format!("{}.{ext}", r.id)));
            }
        }
    }
}

pub fn list() -> CommandResult<Vec<Record>> {
    let mut records = load(&directory()).map_err(|e| e.to_string())?;
    let active = records.iter().take_while(|r| r.state == "watching").count();
    records.truncate(active + RECENT_LIMIT);
    Ok(records)
}

#[cfg(unix)]
pub struct Publisher {
    path: PathBuf,
    _lease: fs::File,
    pub record: Record,
}

#[cfg(unix)]
impl Publisher {
    pub fn start(
        repo: &str,
        summary: Option<&str>,
        only: &[PathBuf],
        preexisting: usize,
        head: &str,
        idle: Duration,
    ) -> io::Result<Self> {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        let dir = directory();
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)?;
        let started_at = now_ms();
        let id = format!("{}-{}", started_at, std::process::id());
        let path = dir.join(format!("{id}.json"));
        let lease = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path.with_extension("live"))?;
        lease.lock()?;
        let publisher = Self {
            path,
            _lease: lease,
            record: Record {
                id,
                repo: repo.into(),
                state: "watching".into(),
                summary: summary.unwrap_or("Automatic commits").into(),
                only: only.to_vec(),
                started_at,
                updated_at: started_at,
                preexisting,
                idle_seconds: idle.as_secs(),
                commits: 0,
                head: head.into(),
                latest_paths: Vec::new(),
                agent_commits: vec![],
            },
        };
        publisher.save()?;
        prune(&dir);
        Ok(publisher)
    }

    fn save(&self) -> io::Result<()> {
        let mut tmp = NamedTempFile::new_in(self.path.parent().unwrap())?;
        serde_json::to_writer(&mut tmp, &self.record)?;
        tmp.flush()?;
        tmp.persist(&self.path)?;
        Ok(())
    }

    pub fn committed(&mut self, head: &str, paths: &[&str]) {
        let r = &mut self.record;
        r.commits += 1;
        r.head = head.into();
        r.latest_paths = paths.iter().map(|p| p.to_string()).collect();
        r.agent_commits.insert(
            0,
            ActivityCommit {
                hash: head.into(),
                date: now_ms(),
                paths: r.latest_paths.iter().take(3).cloned().collect(),
                file_count: paths.len(),
            },
        );
        r.agent_commits.truncate(PAGE);
        self.publish("watching");
    }

    pub fn publish(&mut self, state: &str) {
        self.record.state = state.into();
        self.record.updated_at = now_ms();
        // A display update must not turn a successful Git commit into a failure.
        if let Err(e) = self.save() {
            eprintln!("Cannot update Auto-Git activity: {e}");
        }
    }
}

#[cfg(unix)]
impl Drop for Publisher {
    fn drop(&mut self) {
        if self.record.state == "watching" {
            self.publish("failed");
        }
        let _ = fs::remove_file(self.path.with_extension("live"));
        prune(self.path.parent().unwrap());
    }
}

fn valid_hash(hash: &str) -> bool {
    matches!(hash.len(), 40 | 64) && hash.bytes().all(|c| c.is_ascii_hexdigit())
}

pub fn find(id: &str) -> CommandResult<Record> {
    let r = list()?
        .into_iter()
        .find(|r| r.id == id)
        .ok_or("Session is no longer available.")?;
    if !is_git_repo_path(&r.repo) || repo_key(&r.repo) != r.repo {
        return Err("Worktree is unavailable. Check its location.".into());
    }
    Ok(r)
}

// Anchor the view at the session's last HEAD. Later commits in the same folder
// cannot silently change what a previous session is showing.
pub fn history(id: &str, skip: usize) -> CommandResult<Value> {
    let r = find(id)?;
    history_at(&r.repo, &r.head, skip)
}

fn history_at(repo: &str, head: &str, skip: usize) -> CommandResult<Value> {
    let raw = run_git(
        repo,
        &[
            "-c",
            "core.quotepath=false",
            "log",
            "--first-parent",
            "--no-show-signature",
            "--no-color",
            "--no-renames",
            "--name-only",
            "--no-ext-diff",
            "--no-textconv",
            &format!("--skip={skip}"),
            &format!("--max-count={}", PAGE + 1),
            "--format=%x00%H%x1f%aI%x1f%s",
            head,
            "--",
        ],
    )?;
    let mut entries = raw.split('\0').skip(1);
    let commits: Vec<_> = entries
        .by_ref()
        .take(PAGE)
        .filter_map(|entry| {
            let mut lines = entry.lines();
            let mut parts = lines.next()?.splitn(3, '\x1f');
            let hash = parts.next()?;
            let date = parts.next()?;
            let files: Vec<_> = lines.filter(|line| !line.is_empty()).collect();
            Some(json!({
                "hash":hash, "date":date, "message":parts.next().unwrap_or(""),
                "paths":files.iter().take(3).collect::<Vec<_>>(), "fileCount":files.len()
            }))
        })
        .collect();
    Ok(json!({"commits": commits, "more": entries.next().is_some()}))
}

pub fn diff(id: &str, hash: &str) -> CommandResult<String> {
    let r = find(id)?;
    diff_at(&r.repo, &r.head, hash)
}

fn diff_at(repo: &str, head: &str, hash: &str) -> CommandResult<String> {
    if !valid_hash(hash) || run_git(repo, &["merge-base", "--is-ancestor", hash, head]).is_err() {
        return Err("This commit is outside the session history.".into());
    }
    let raw = run_git(
        repo,
        &[
            "show",
            "--format=",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            hash,
            "--",
        ],
    )?;
    let mut display = raw.chars().take(100_000).collect::<String>();
    if display.len() < raw.len() {
        display.push_str("\n… Diff truncated for display.");
    }
    Ok(display)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_desktop_operations_in_the_same_process_can_share_a_lease() {
        let root = TempDir::new().unwrap();
        let git = root.path().join(".git");
        fs::create_dir(&git).unwrap();
        let path = root.path().to_str().unwrap();
        let first = desktop_lease(path).unwrap();
        let second = desktop_lease(&format!("{path}/.")).unwrap();
        let outside = fs::File::open(git.join("auto-git-agent.lock")).unwrap();
        assert!(outside.try_lock().is_err());
        drop(first);
        assert!(outside.try_lock().is_err());
        drop(second);
        outside.try_lock().unwrap();
        assert_eq!(desktop_lease(path).unwrap_err(), BUSY);
    }

    #[test]
    fn retention_skips_unrelated_files_and_preserves_every_live_session() {
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        let live = fs::File::create(root.join("0.live")).unwrap();
        live.lock().unwrap();
        fs::write(root.join("unrelated.json"), "{}").unwrap();
        for n in 0..=25 {
            let item = Record {
                id: n.to_string(),
                repo: "/project".into(),
                state: "watching".into(),
                summary: "test".into(),
                only: vec![],
                started_at: 0,
                updated_at: n,
                idle_seconds: 600,
                preexisting: 0,
                commits: 0,
                head: "a".repeat(40),
                latest_paths: vec![],
                agent_commits: vec![],
            };
            fs::write(
                root.join(format!("{n}.json")),
                serde_json::to_string(&item).unwrap(),
            )
            .unwrap();
        }
        prune(root);
        let all = load(root).unwrap();
        assert_eq!(all.len(), 1 + RECENT_LIMIT);
        assert_eq!(all[0].state, "watching");
        assert_eq!(all[1].id, "25");
        assert_eq!(all.last().unwrap().id, "6");
        assert!(root.join("unrelated.json").exists());
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;
    #[test]
    fn activity_history_stays_at_the_session_head_and_limits_the_diff() {
        let root = TempDir::new().unwrap();
        let repo = root.path().to_str().unwrap();
        let git = |args: &[&str]| run_git(repo, args).unwrap();
        git(&["init", "-q"]);
        git(&["config", "user.email", "test@example.test"]);
        git(&["config", "user.name", "Test"]);
        git(&["config", "commit.gpgSign", "false"]);
        fs::write(root.path().join("two words"), "first").unwrap();
        git(&["add", "two words"]);
        git(&["commit", "-qm", "Original <file>"]);
        let first = git(&["rev-parse", "HEAD"]);
        fs::write(root.path().join("two words"), "next").unwrap();
        git(&["commit", "-qam", "Later"]);
        let later = git(&["rev-parse", "HEAD"]);
        let data = history_at(repo, first.trim(), 0).unwrap();
        assert_eq!(data["commits"].as_array().unwrap().len(), 1);
        assert_eq!(data["commits"][0]["paths"][0], "two words");
        assert_eq!(data["commits"][0]["message"], "Original <file>");
        assert_eq!(data["more"], false);
        assert!(diff_at(repo, first.trim(), first.trim())
            .unwrap()
            .contains("+first"));
        assert!(diff_at(repo, first.trim(), later.trim()).is_err());
        assert!(diff_at(repo, first.trim(), "--all").is_err());
    }
}
