# Auto-Git

Auto-Git turns file changes into local Git commits. Use the desktop app to monitor folders over time, or let a coding agent start a temporary watch for one task.

**New in 1.1.0** · [AI agent integration](#ai-agent-integration) · [Agent sessions](#review-agent-sessions)

[Desktop app](#desktop-app) · [Build from source](#build-from-source) · [Earlier installers](#earlier-desktop-installers)

## AI agent integration

Codex and other coding agents can use the headless CLI, `auto-git-agent`, from a shell. The agent chooses the repository, paths and commit subject. Auto-Git watches those paths, groups nearby saves into commits and reports the resulting hashes as JSON. The CLI works without Ollama or a running desktop app. It leaves **Monitored Folders** unchanged.

For example, an agent adding filename filters can watch `src/` and `tests/` while you edit `README.md`. Your README stays out of the commits. **Anyone's edits inside the watched paths can be committed**, including changes you make in another editor. Use a separate Git worktree if you need to edit the same files independently.

### Install the CLI on macOS

Get the `v1.1.0` source from [GitHub](https://github.com/giers10/auto-git-gui/tree/v1.1.0) or [Gitea](https://giers10.uber.space/giers10/auto-git-gui/src/tag/v1.1.0). Building requires Git, Node.js, npm, Rust 1.89 or newer, Cargo and the Xcode Command Line Tools.

In the Auto-Git source directory, double-click **Install Agent.command** in Finder or run the following in Terminal.

```sh
"./Install Agent.command"
"$HOME/.local/bin/auto-git-agent" --help
```

This builds and installs the CLI at `~/.local/bin/auto-git-agent`. The desktop app is a [separate build](#build-from-source). Unix builds also accept `auto-git --headless` with the same commands. The headless interface is unavailable on Windows.

### Configure a coding agent

The agent needs a shell that can keep a foreground process running while it edits. Auto-Git reads the first nonempty value of `AUTO_GIT_SESSION`, `CODEX_THREAD_ID` or `CODEX_SESSION_ID` to identify the owner. Codex can use its existing thread ID. For other clients, set a unique `AUTO_GIT_SESSION` per task and pass the same value to every shell for that task. Shells without any of these variables share the default owner `terminal`.

You can add these instructions to your agent's project guide, such as `AGENTS.md`.

```text
Use ~/.local/bin/auto-git-agent for local commits during editing tasks.
Run `~/.local/bin/auto-git-agent status "$(git rev-parse --show-toplevel)"`.
Respect paused folders, desktop monitoring and other sessions' watches.
If inactive, run watch on that root with one --only per task path and
a short --message. Keep the process running. Wait for state "watching"
before editing and leave staging and commits to Auto-Git while it runs.
Check status after interruptions and before finishing. Stop only the watch
you started, after confirming its id and owned=true. Check Git history
and git status. Report the commit count, latest hash and uncommitted changes.
```

### Run a task

**1. Check the target project.** Start in the project you want to edit. It needs a first commit, a checked-out branch and a configured Git identity.

```sh
ag="$HOME/.local/bin/auto-git-agent"
repo="$(git rev-parse --show-toplevel)"
"$ag" status "$repo"
```

| JSON `state` | What the agent should do |
| --- | --- |
| `inactive` | Start a watch for this task. |
| `watching` | Check `owned`, `id` and `only`. Leave another session's watch alone. |
| `desktop` | The desktop app handles commits. Leave it in control. |
| `paused` | Respect the saved pause. Leave monitoring off. |

**2. Start the watch** when the state is `inactive`. In the same shell, select the files or directories for your task.

```sh
"$ag" watch "$repo" --only src --only tests --message "Add filename filters"
```

Keep this process running in the foreground. **Wait for the first JSON line with `"state":"watching"` before editing.**

After about 1.8 seconds without another file event, Auto-Git checks for eligible changes. Each commit uses the supplied subject and lists the changed paths in its body. The watcher writes a JSON line with `event` set to `commit`, the new `head` hash and the committed `paths`.

**3. Check progress** in a second shell in the same project and agent session.

```sh
ag="$HOME/.local/bin/auto-git-agent"
repo="$(git rev-parse --show-toplevel)"
"$ag" status "$repo"
```

For example, these fields from a `status` response show one automatic commit and one file excluded because it had changes before the watch began.

```json
{"state":"watching","owned":true,"only":["src","tests"],"preexisting":1,"commits":1}
```

The full response also includes the session `id`, repository path, task summary and latest `head`. To save pending changes immediately and keep watching, the owner can run `"$ag" flush "$repo"`.

**4. Finish the task.** Only the owner should stop the watch. The `stop` command flushes eligible changes one last time and tells the foreground process to exit.

```sh
"$ag" stop "$repo"
git status --short
git log -1 --oneline
```

Check for a successful exit and `"state":"stopped"`. Compare the final `head` with Git history and review any remaining edits. After ten minutes without an automatic commit, the watcher tries a final flush and expires if nothing was committed. Use `--idle SECONDS` (1–3600) to change the timeout.

### What gets committed

- **Scope.** Repeat `--only` for literal, repository-relative paths. Directories include descendants. Omitting `--only` includes eligible changes throughout the worktree.
- **Existing edits.** Files already modified or untracked at startup stay excluded for the entire session, even if edited again. Review pending changes before restarting an expired watch.
- **Ignored files.** Git-ignored untracked files and common build, dependency and credential paths are skipped. Keep project-specific secrets and generated files in `.gitignore`.
- **Git state.** Auto-Git refuses to commit over staged work, conflicts, a detached HEAD or an in-progress Git operation. An unexpected branch or HEAD change also stops the watch. On failure, check the exit code and the JSON error on standard error before restarting.
- **Local commits.** Headless sessions run normal Git hooks. Auto-Git itself makes no Ollama requests, rewrites no history and never pushes during a headless session.

### Review agent sessions

In the Auto-Git 1.1.0 sidebar, look for **Agent sessions** above **Monitored Folders**. Select a project to see its task, watched paths, commit count and latest hash. Expand a commit to read its diff. **Before this session** separates older history from the agent's work.

Expand **Recent sessions** to see the last 20 sessions that ended, including timeouts and interruptions. You can also list live and recent sessions with the app closed.

```sh
"$HOME/.local/bin/auto-git-agent" list
```

On macOS, session records live in `~/Library/Application Support/Auto-Git/agent-sessions`. Each includes a preview of up to 20 commits with hashes, times and up to three paths per commit. Previews work offline. Diffs and older history are loaded from the original repository and may require macOS folder access.

Only one watcher can own a worktree. If the desktop app opens while an agent owns an enabled folder, it waits for the agent to finish, then watches future writes. To keep monitoring a new project after a session ends, select the clean worktree under **Recent sessions**, click **Monitor folder…** and confirm **Start monitoring**. Desktop monitoring covers the whole folder.

## Desktop app

Use [the 1.1.0 build](#build-from-source) to review agent activity or keep a project under continuous monitoring. You can browse agent sessions without adding any folders.

- **Add Folder** enables monitoring immediately and can commit existing changes. For a folder without a Git repository, choose **Init Repo** to start its watcher.
- **Monitored Folders** lets you pause or resume a folder, inspect commits and diffs, and navigate history. The cat in the window reacts to Git activity.
- **Settings** controls the theme, autostart, tray behavior and thresholds for rewriting desktop commit messages.
- **Generate README** and AI commit messages use [Ollama](https://ollama.com/). The desktop defaults are `qwen2.5-coder:32b` for README generation and `qwen2.5-coder:7b` for commit messages. You can change them in Settings.
- **Push** uses a Gitea API token from Settings and targets `giers10.uber.space`. It can create a public repository there. Review your files before publishing.

### Git safety behavior

- Desktop monitoring checks for existing changes at startup and when you resume a folder. During a watch, it stages the paths reported by filesystem events. Build output and dependency folders such as `node_modules`, `dist-tauri`, and `src-tauri/target` are excluded.
- Auto-Git refuses to commit when the index already contains staged work or when Git is rebasing, merging, resolving conflicts, or using a detached HEAD.
- Scheduled message rewrites create new commit IDs. Auto-Git rebuilds the affected commits and verifies their trees, parent relationships, metadata and expected messages before updating the branch. It keeps no backup branch. The **Reword** button preference applies only to manual rewording.
- Commit history follows local branches, so **Jump Here** can navigate backward and forward while `HEAD` is detached. Jumping to a commit that is the unique tip of a local branch reattaches that branch.
- Automatic commit-message rewriting checks Git state before contacting Ollama. It limits diffs to the model context, requests structured JSON and records each batch to avoid retrying a failed request after an app restart.
- **Rewrite all** processes the paw-marked commits in the current HEAD history in one model request and one history update. Reword, paw retry and Rewrite all preserve staged, unstaged and untracked changes. Conflicts, detached HEAD and in-progress Git operations block these actions before a model request.
- Monitoring and message rewriting never automatically stash, force a checkout, abort a rebase or hard-reset the worktree. Commit squashing is disabled.

## Build from source

For the 1.1.0 desktop app, check out the `v1.1.0` tag and install Git, Node.js, npm, Rust, Cargo and the Tauri build prerequisites for your platform. Run the following in the Auto-Git source directory.

```sh
npm ci
npm run dist
```

On macOS, use `npm run dist -- --bundles app` to build just the app. Packages appear under `src-tauri/target/release/bundle/`. To install the CLI separately, follow [Install the CLI on macOS](#install-the-cli-on-macos).

### Development and tests

Run `./run.sh` on macOS or `npm start` after `npm ci` to start the Tauri development app. To isolate testing from your usual watch list, set `AUTO_GIT_DATA_DIR` to the same absolute scratch directory for the development app and test CLI. Use disposable repositories for automatic commits.

```sh
npm ci
npm run prepare:tauri-frontend
cargo test --locked --manifest-path src-tauri/Cargo.toml
```

### Earlier desktop installers

These **1.0.0** packages predate agent sessions. Use the 1.1.0 source above for the new features.

[macOS arm64](https://victorgiers.com/auto-git/Auto-Git-1.0.0-macOS-arm64.dmg) · [Windows x64](https://victorgiers.com/auto-git/Auto-Git-1.0.0-Setup-Windows-x64.exe) · [Windows ARM64](https://victorgiers.com/auto-git/Auto-Git-1.0.0-Setup-Windows-ARM64.exe)

## License

Auto-Git by Victor Giers is licensed under the MIT License.

*README written with AI assistance.*
