#![cfg(unix)]
use serde_json::Value;
use std::{
    fs,
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
    time::Duration,
};
use tempfile::TempDir;
use wait_timeout::ChildExt;

fn git(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(repo)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{:?}: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_string()
}

fn fixture() -> TempDir {
    let dir = tempfile::Builder::new()
        .prefix("active project ")
        .tempdir()
        .unwrap();
    let repo = dir.path();
    git(repo, &["init", "-q"]);
    git(repo, &["config", "user.name", "Agent Test"]);
    git(repo, &["config", "user.email", "agent@example.test"]);
    git(repo, &["config", "commit.gpgSign", "false"]);
    fs::create_dir(repo.join("src")).unwrap();
    for file in ["before", "src/old", "src/user", "src/[abc]", "src/a"] {
        fs::write(repo.join(file), "original").unwrap();
    }
    fs::write(repo.join(".gitignore"), "ignored/\n").unwrap();
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "initial"]);
    dir
}

fn cli(repo: &Path, action: &str) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_auto-git"));
    cmd.env("AUTO_GIT_DATA_DIR", repo.join(".git/test-data"))
        .env("AUTO_GIT_SESSION", "test")
        .args(["--headless", action])
        .arg(repo);
    cmd
}

fn request(repo: &Path, action: &str) -> Value {
    let output = cli(repo, action).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

struct Watch(Child);
impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn watch(repo: &Path, args: &[&str]) -> Watch {
    let mut process = Watch(
        cli(repo, "watch")
            .args(args)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut ready = String::new();
    BufReader::new(process.0.stdout.as_mut().unwrap())
        .read_line(&mut ready)
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&ready).unwrap()["state"],
        "watching"
    );
    process
}

#[test]
fn stops_only_its_own_watch_and_limits_commits_to_session_paths() {
    let dir = fixture();
    let repo = dir.path();
    let other = fixture();
    fs::write(repo.join("src/user"), "existing work").unwrap();
    let _w = watch(repo, &["--only", "src", "--message", "Improve feature"]);
    assert_eq!(request(repo, "status")["preexisting"], 1);
    assert_eq!(request(other.path(), "status")["state"], "inactive");
    assert!(!cli(repo, "watch")
        .args(["--idle", "1"])
        .output()
        .unwrap()
        .status
        .success());
    assert!(!cli(repo, "stop")
        .env("AUTO_GIT_SESSION", "other")
        .output()
        .unwrap()
        .status
        .success());
    assert_eq!(request(repo, "status")["owned"], true);
    fs::write(repo.join("src/user"), "more existing work").unwrap();
    fs::write(repo.join("before"), "outside scope").unwrap();
    fs::write(repo.join("src/new file"), "added").unwrap();
    fs::write(repo.join("src/.env.local"), "private").unwrap();
    fs::write(repo.join("src/auth.json"), "private").unwrap();
    fs::write(repo.join("src/package-lock.json"), "{}").unwrap();
    fs::create_dir(repo.join("src/ignored")).unwrap();
    fs::write(repo.join("src/ignored/cache"), "generated").unwrap();
    fs::remove_file(repo.join("src/old")).unwrap();
    assert_eq!(request(repo, "flush")["commits"], 1);
    assert_eq!(
        git(
            repo,
            &["diff", "--name-only", "--no-renames", "HEAD^", "HEAD"]
        ),
        "src/new file\nsrc/old\nsrc/package-lock.json"
    );
    assert!(git(repo, &["log", "-1", "--format=%s"]).starts_with("Improve feature"));
    fs::write(repo.join("src/new file"), "latest").unwrap();
    assert_eq!(request(repo, "stop")["commits"], 2);
    assert_eq!(request(repo, "status")["state"], "inactive");
    assert_eq!(git(repo, &["show", "HEAD:src/user"]), "original");
    assert_eq!(git(repo, &["show", "HEAD:src/new file"]), "latest");
    assert_eq!(git(repo, &["show", "HEAD:before"]), "original");
}

#[test]
fn watcher_detects_edits_and_handles_literal_paths() {
    let dir = fixture();
    let repo = dir.path();
    let _w = watch(repo, &["--only", "src/[abc]"]);
    fs::write(repo.join("src/a"), "user").unwrap();
    fs::write(repo.join("src/[abc]"), "agent").unwrap();
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(200));
        if git(repo, &["rev-list", "--count", "HEAD"]) == "2" {
            break;
        }
    }
    assert_eq!(git(repo, &["show", "HEAD:src/[abc]"]), "agent");
    assert_eq!(git(repo, &["show", "HEAD:src/a"]), "original");
    assert_eq!(request(repo, "stop")["commits"], 1);
}

#[test]
fn inactivity_ends_monitoring() {
    let dir = fixture();
    let repo = dir.path();
    let mut w = watch(repo, &["--idle", "1"]);
    assert!(w
        .0
        .wait_timeout(Duration::from_secs(8))
        .unwrap()
        .unwrap()
        .success());
    assert_eq!(request(repo, "status")["state"], "inactive");
    assert_eq!(list(&repo.join(".git/test-data"))[0]["state"], "expired");
}

#[test]
fn staged_and_detached_work_are_preserved() {
    let dir = fixture();
    let repo = dir.path();
    let initial = git(repo, &["rev-parse", "HEAD"]);
    let _w = watch(repo, &[]);
    fs::write(repo.join("src/user"), "my staged changes").unwrap();
    git(repo, &["add", "src/user"]);
    assert!(!cli(repo, "flush").output().unwrap().status.success());
    assert!(!cli(repo, "watch")
        .args(["--idle", "1"])
        .output()
        .unwrap()
        .status
        .success());
    assert_eq!(git(repo, &["diff", "--cached", "--name-only"]), "src/user");
    assert_eq!(git(repo, &["rev-parse", "HEAD"]), initial);
    git(repo, &["commit", "-qm", "manual"]);
    git(repo, &["switch", "--detach"]);
    assert!(!cli(repo, "watch")
        .args(["--idle", "1"])
        .output()
        .unwrap()
        .status
        .success());
}

#[test]
fn rejects_dirty_renames_and_file_to_directory_changes() {
    for dirty in [true, false] {
        let dir = fixture();
        let repo = dir.path();
        let initial = git(repo, &["rev-parse", "HEAD"]);
        if dirty {
            fs::write(repo.join("before"), "personal").unwrap();
        }
        let _watch = watch(repo, &[]);
        if dirty {
            fs::rename(repo.join("before"), repo.join("now")).unwrap();
        } else {
            fs::remove_file(repo.join("before")).unwrap();
            fs::create_dir(repo.join("before")).unwrap();
            fs::write(repo.join("before/.env"), "sensitive").unwrap();
            fs::write(repo.join("before/code"), "code").unwrap();
        }
        assert!(!cli(repo, "flush").output().unwrap().status.success());
        assert_eq!(git(repo, &["rev-parse", "HEAD"]), initial);
        assert!(git(repo, &["diff", "--cached", "--name-only"]).is_empty());
    }
}

#[test]
fn failed_hook_leaves_the_real_index_untouched() {
    use std::os::unix::fs::PermissionsExt;
    let dir = fixture();
    let repo = dir.path();
    let hook = repo.join(".git/hooks/pre-commit");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    git(repo, &["config", "core.hooksPath", ".git/hooks"]);
    fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    let _watch = watch(repo, &[]);
    fs::write(repo.join("new"), "changes").unwrap();
    let result = cli(repo, "flush").output().unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("commit failed"));
    assert_eq!(git(repo, &["status", "--short"]), "?? new");
    assert!(!repo.join(".git/index.lock").exists());
    assert_eq!(list(&repo.join(".git/test-data"))[0]["state"], "failed");
}

#[test]
fn generated_subtrees_and_ignored_credentials_are_excluded() {
    let dir = fixture();
    let repo = dir.path();
    let _w = watch(repo, &[]);
    for name in [
        ".cache",
        "logs",
        "src/Test.app",
        "out",
        ".pytest_cache",
        "src/target",
        "src/venv",
    ] {
        fs::create_dir_all(repo.join(name)).unwrap();
        fs::write(repo.join(name).join("nested"), "generated").unwrap();
    }
    fs::write(repo.join("src/.env.example"), "NAME=").unwrap();
    fs::write(repo.join("src/.env"), "private").unwrap();
    fs::write(repo.join("src/what.key"), "private").unwrap();
    assert_eq!(request(repo, "stop")["commits"], 1);
    assert_eq!(
        git(repo, &["diff", "--name-only", "HEAD^", "HEAD"]),
        "src/.env.example"
    );
}

#[test]
fn does_not_overwrite_another_git_clients_lock() {
    let dir = fixture();
    let repo = dir.path();
    let initial = git(repo, &["rev-parse", "HEAD"]);
    let _w = watch(repo, &[]);
    let lock = repo.join(".git/index.lock");
    fs::write(&lock, "other process").unwrap();
    fs::write(repo.join("before"), "pending").unwrap();
    assert!(!cli(repo, "flush").output().unwrap().status.success());
    assert_eq!(fs::read_to_string(lock).unwrap(), "other process");
    assert_eq!(git(repo, &["rev-parse", "HEAD"]), initial);
}

#[test]
fn changes_outside_the_session_stop_the_watch() {
    let dir = fixture();
    let repo = dir.path();
    let _w = watch(repo, &[]);
    git(repo, &["commit", "--allow-empty", "-qm", "external"]);
    fs::write(repo.join("before"), "still pending").unwrap();
    assert!(!cli(repo, "flush").output().unwrap().status.success());
    assert_eq!(git(repo, &["log", "-1", "--format=%s"]), "external");
    assert_eq!(git(repo, &["diff", "--name-only"]), "before");
}

fn list(data: &Path) -> Vec<Value> {
    let output = Command::new(env!("CARGO_BIN_EXE_auto-git"))
        .env("AUTO_GIT_DATA_DIR", data)
        .args(["--headless", "list"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn live_and_recent_activity_tracks_only_agent_commits_without_enrolling() {
    let dir = fixture();
    let repo = dir.path();
    let data = repo.join(".git/test-data");
    assert!(list(&data).is_empty());
    assert!(!data.exists());
    fs::write(repo.join("before"), "already dirty").unwrap();
    let mut agent = watch(repo, &["--only", "src", "--message", "Change a <label>"]);
    let first = list(&data);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0]["state"], "watching");
    assert_eq!(first[0]["summary"], "Change a <label>");
    assert_eq!(first[0]["preexisting"], 1);
    assert_eq!(first[0]["only"][0], "src");
    assert_eq!(first[0]["commits"], 0);
    assert_eq!(first[0]["id"], request(repo, "status")["id"]);
    assert!(first[0].get("owner").is_none());
    fs::write(repo.join("src/a"), "one").unwrap();
    request(repo, "flush");
    let during = list(&data);
    assert_eq!(during[0]["commits"], 1);
    assert_eq!(during[0]["latestPaths"][0], "src/a");
    assert_eq!(during[0]["head"], git(repo, &["rev-parse", "HEAD"]));
    fs::write(repo.join("src/b"), "two").unwrap();
    let stop = request(repo, "stop");
    assert!(agent.0.wait().unwrap().success());
    let recent = list(&data);
    assert_eq!(recent[0]["state"], "stopped");
    assert_eq!(recent[0]["commits"], 2);
    assert_eq!(recent[0]["head"], stop["head"]);
    let cached = recent[0]["agentCommits"].as_array().unwrap();
    assert_eq!(cached.len(), 2);
    assert_eq!(cached[0]["hash"], stop["head"]);
    assert_eq!(cached[0]["paths"][0], "src/b");
    assert_eq!(cached[1]["paths"][0], "src/a");
    assert_eq!(cached[1]["hash"], during[0]["head"]);
    assert_eq!(recent[0]["id"], first[0]["id"]);
    assert_eq!(git(repo, &["status", "--short"]), " M before");
    assert!(!data.join("config.json").exists());
    let _next = watch(repo, &["--message", "Different task"]);
    let next = list(&data);
    assert_eq!(next.len(), 2);
    assert_eq!(next[0]["state"], "watching");
    assert_ne!(next[0]["id"], first[0]["id"]);
    assert_eq!(next[1]["head"], stop["head"]);
    request(repo, "stop");
}

#[test]
fn crashed_watch_is_never_reported_live_or_mistaken_for_a_new_one() {
    let dir = fixture();
    let repo = dir.path();
    let data = repo.join(".git/test-data");
    let first = watch(repo, &[]);
    let id = list(&data)[0]["id"].clone();
    drop(first);
    assert_eq!(list(&data)[0]["state"], "interrupted");
    let _next = watch(repo, &[]);
    let next = list(&data);
    assert_eq!(next[0]["state"], "watching");
    assert_ne!(next[0]["id"], id);
    assert_eq!(next[1]["state"], "interrupted");
    request(repo, "stop");
}

#[test]
fn saved_pause_and_exclusive_desktop_lock_are_respected() {
    let dir = fixture();
    let repo = dir.path();
    let data = repo.join(".git/test-data");
    fs::create_dir_all(&data).unwrap();
    let config = data.join("config.json");
    let paused = serde_json::json!({"folders": [{"path":repo, "monitoring":false}]}).to_string();
    fs::write(&config, &paused).unwrap();
    assert_eq!(request(repo, "status")["state"], "paused");
    assert!(!cli(repo, "watch").output().unwrap().status.success());
    assert_eq!(fs::read_to_string(&config).unwrap(), paused);
    fs::remove_file(config).unwrap();
    let lock = fs::File::create(repo.join(".git/auto-git-agent.lock")).unwrap();
    lock.try_lock().unwrap();
    assert!(!cli(repo, "watch").output().unwrap().status.success());
    drop(lock);
    let mut agent = watch(repo, &[]);
    let contender = fs::File::open(repo.join(".git/auto-git-agent.lock")).unwrap();
    assert!(contender.try_lock().is_err());
    request(repo, "stop");
    agent.0.wait().unwrap();
    contender.try_lock().unwrap();
}
