# Auto-Git

**Author:** Victor Giers

> ⚠️ **This README.md has been automatically generated using AI and might contain hallucinations or inaccuracies. Please proceed with caution!**

Auto-Git is a unique and interactive desktop application designed to help you manage your Git repositories with ease. It features a playful cat mascot that guides you through various Git operations, making the process more engaging and user-friendly.

---

## Headless sessions for coding agents on Mac

### See agent activity in the desktop app

Open **Auto-Git → Agent sessions** to see running watches. Select a worktree to see its task, watched paths, automatic commit count and latest hash. The agent saves a preview of its latest 20 commits, including hashes, times and up to three paths per commit. Browsing this preview works even with the worktree offline. Expand a commit to read its diff or load older commits on demand. These actions read the original repository and may prompt for macOS folder access. Earlier commits appear under **Before this session**.

**Recent sessions** keeps the last 20 ended sessions on this Mac, including idle timeouts and interruptions. The summaries, paths, times and Git hashes are stored separately from settings in `~/Library/Application Support/Auto-Git/agent-sessions`. Diffs are read from the local repo when opened. From a terminal, `~/.local/bin/auto-git-agent list` shows the same activity, even with the GUI closed.

Watching a project from an agent leaves **Monitored Folders** unchanged. To keep watching a clean, unsaved project after the agent finishes, select it under **Recent sessions**, click **Monitor folder…** and confirm **Start monitoring**. Desktop monitoring applies to the whole folder and uses normal desktop settings. Previously paused folders stay paused.

Only one watcher can own a Git worktree. If the desktop opens during an agent watch of an already enabled folder, it waits for the agent to finish, then watches future writes. It leaves out-of-scope edits alone during that handoff. If the desktop already owns a folder, the CLI reports `desktop`. Leave Git writes to that desktop watcher.

### Run a headless session

Double-click **Install Agent.command** to install or update `~/.local/bin/auto-git-agent`. Building requires Git, Node, Rust 1.89 or later and the macOS build tools. The installer leaves the desktop app and its saved folders alone.

Run one foreground watcher for the duration of a task. Use a project with an existing first commit. This example watches two paths in the current repository.

```sh
ag="$HOME/.local/bin/auto-git-agent"
repo="$(git rev-parse --show-toplevel)"
"$ag" status "$repo"
"$ag" watch "$repo" --only src --only tests --message "Add filename filters"
```

Wait for the JSON event with state `watching` before editing. The agent can keep the foreground process in a command session and use a separate shell in the same thread for the following commands.

```sh
~/.local/bin/auto-git-agent status "$PWD"
~/.local/bin/auto-git-agent flush "$PWD"
~/.local/bin/auto-git-agent stop "$PWD"
```

Run these commands at the repository root. `flush` saves eligible edits immediately. `stop` performs a final flush and exits. Check the exit status and `git status` for any remaining changes. Without a stop request, the watch expires after ten minutes without an automatic commit. Use `--idle SECONDS` from 1 through 3600 to change that timeout.

- Repeat `--only` for individual files or directories relative to the repo root. Omitting it includes eligible changes throughout this repo. Changes from any editor within scope can be committed. Files dirty at startup stay excluded for the session. Keep local secrets and generated data in .gitignore.
- Auto-Git groups nearby writes and commits them locally. Pass `--message` to set the subject. Headless sessions have no tray, scheduled rewrites, Ollama requests, remote operations or persistent enrollment. Normal Git hooks still run and can modify a commit.
- One session owns a worktree at a time. Controls use `AUTO_GIT_SESSION`, then `CODEX_THREAD_ID`, then `CODEX_SESSION_ID`. Other clients can set a stable `AUTO_GIT_SESSION` in both shells. Interactive shells share a default owner. A status reply with `owned: false` identifies another session.
- The watcher respects existing desktop monitoring and pauses. A staged index, detached HEAD, conflicting operation, unexpected branch change or ambiguous move stops automatic commits. Review the error and the working tree before trying again.
- The same entry point is available as `auto-git --headless` in new Unix builds. Run `cargo test --locked --manifest-path src-tauri/Cargo.toml` for the desktop and headless tests.

## Features

- **Interactive Cat Mascot**: A cute cat character that provides feedback and assistance during Git operations.  
- **Intelligent Committing**: Set thresholds for automatic committing based on file changes or time intervals.  
- **README Generation**: Automatically generate `README.md` files for your repositories using AI models.  
- **Folder Management**: Easily add, remove, and select Git folders to monitor.  
- **Commit History**: View commit history with detailed diffs and options to revert or checkout commits.  
- **Push to Gitea**: Push your commits directly to a Gitea server with ease.  
- **Customizable Settings**: Adjust various settings such as sky mode, autostart, and commit thresholds.  

---

## Prerequisites

Before installing Auto-Git, ensure that both **Git** and **Ollama** are installed and available in your system’s PATH:

1. **Git**  
   - Download and install from [https://git-scm.com/downloads](https://git-scm.com/downloads)  
   - Verify with:  
      ```bash
      git --version
      ```

2. **Ollama**  
   - Download and install from [https://ollama.com](https://ollama.com)  
   - Verify with:  
      ```bash
      ollama --version
      ```

---

## Installation

Download the latest release for your platform:

- **macOS (arm64)**  
  [Auto-Git 1.0.0 (macOS arm64).dmg](https://victorgiers.com/auto-git/Auto-Git-1.0.0-macOS-arm64.dmg)

- **Windows (x64)**  
  [Auto-Git 1.0.0 (Setup Windows x64).exe](https://victorgiers.com/auto-git/Auto-Git-1.0.0-Setup-Windows-x64.exe)

- **Windows (ARM64)**  
  [Auto-Git 1.0.0 (Setup Windows ARM64).exe](https://victorgiers.com/auto-git/Auto-Git-1.0.0-Setup-Windows-ARM64.exe)

*(Linux builds coming soon.)*

1. Download the appropriate installer for your system.  
2. Run the installer and follow the on-screen instructions.  
3. Launch **Auto-Git** from your applications menu (macOS) or Start menu (Windows).  

---

## Usage

1. **Add a Folder**  
   - Click on **“Add Folder”** to select and add a Git repository to Auto-Git.  
2. **Monitor Folders**  
   - Select a folder in the sidebar to monitor its changes and view commit history.  
3. **Commit Changes**  
   - Auto-Git will automatically commit changes when thresholds are reached, or you can manually commit with a custom message.  
4. **Generate README**  
   - Use the built-in AI integration to generate or update a `README.md` for any monitored repository.  
5. **Push to Gitea**  
   - Configure your Gitea API key in **Settings**, then push commits directly from Auto-Git.  

### Git safety behavior

- Headless monitoring excludes files that were already dirty when the session started. Desktop monitoring can pick up existing changes.
- Monitoring commits only paths reported by filesystem events. It never stages the whole repository.
- Build output and dependency folders such as `node_modules`, `dist-tauri`, and `src-tauri/target` are always excluded.
- Auto-Git refuses to commit when the index already contains staged work or when Git is rebasing, merging, resolving conflicts, or using a detached HEAD.
- Threshold- and timer-based commit-message rewrites rebuild commit objects directly without checkout, rebase, hooks, signing, or staging. Every rewritten and descendant commit is checked for identical tree, topology, metadata, and the expected message before the guarded branch compare-and-swap. They do not retain a duplicate history ref. The Reword button preference affects only that button, not scheduled rewrites.
- Commit history follows local branches, so **Jump Here** can navigate backward and forward while `HEAD` is detached. Jumping to a commit that is the unique tip of a local branch reattaches that branch.
- Starting monitoring reconciles Git changes already present in the working tree, including changes made while monitoring was paused, and commits only those reported paths through the normal guarded monitoring pipeline.
- Adding any folder immediately enables monitoring in the UI. Existing Git repositories start their watcher at once; non-repositories stay armed and attach the watcher automatically when **Init Repo** completes, without another Play click.
- Automatic commit-message rewriting performs all Git safety checks before contacting Ollama, bounds diffs to the configured model context, requests an exact JSON schema, and stops after the first failed automatic attempt instead of retrying on each scheduler tick.
- **Rewrite all** is shown whenever the current HEAD history contains paw-marked commits and rewrites all of them in one manually initiated model request and one transactional history update.
- Every automatic candidate batch receives a persisted one-shot identifier before its model request. The same batch can never be sent automatically again, including after a failure or app restart.
- Reword, paw retry, and Rewrite all run their Git preflight synchronously. Dirty, staged, and untracked working changes are preserved because message rewriting never touches the worktree or index. Conflicts, detached HEAD, and in-progress Git operations return an immediate UI error and start no model request.
- Automatic stashing, forced checkout, rebase abort, and hard-reset recovery are not used by monitoring or commit-message rewriting.
- Commit squashing is temporarily disabled until it uses an equivalently isolated transactional mechanism.

---

## Settings

- **Sky Mode**:  
  Toggle between light and dynamic themes that adjust color to the current sky color in your area.  
- **Autostart**:  
  Enable or disable Auto-Git to start automatically on system boot.  
- **Close to Tray**:  
  Minimize Auto-Git to the system tray instead of closing it completely.  
- **Intelligent Commit Thresholds**:  
  Set file change or time-based thresholds for automatic commits.  
- **AI Model Selection**:  
  - Default for commit message inference: `qwen2.5-coder:7b`  
  - Default for README generation: `qwen2.5-coder:32b`  
- **Gitea API Key**:  
  Enter your Gitea API token to push repositories online with one click.  

---

## Build from Source

If you want to build Auto-Git yourself, follow these steps:

1. Clone or download the repository to your local machine.  
2. Install Node.js, npm, Rust, and the Tauri prerequisites for your operating system.  
3. Open a terminal, navigate into the project folder, and run:  
   ```bash
   npm ci
   ```  
4. Run the app in development mode:  
   ```bash
   ./run.sh
   ```  
   The development script prepares dependencies and the local stylesheet. To isolate test repos and sessions from your normal watch list, set an absolute `AUTO_GIT_DATA_DIR` for both the development process and its test CLI. Use disposable repos when testing automatic commits.

5. Build the Tauri distributables (use `npm run dist -- --bundles app` for just the macOS app):
   ```bash
   npm run dist
   ```  
6. The output installers/packages will be located under `src-tauri/target/release/bundle/`.  

---

## License

This project is licensed under the MIT License. See [LICENSE](LICENSE) for details.  
