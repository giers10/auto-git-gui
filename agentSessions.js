// This view has its own selection. Browsing a session never selects, adds,
// resumes or rewrites a repository in the regular desktop view.
window.createAgentSessions = function (renderFolders) {
  const api = window.electronAPI;
  const el = id => document.getElementById(id);
  const active = s => s.state === 'watching';
  const project = s => s.repo.split('/').pop();
  const states = {
    watching: 'Watching', stopped: 'Finished', expired: 'Idle timeout',
    interrupted: 'Interrupted', failed: 'Failed'
  };
  const time = ms => new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  const date = ms => new Date(ms).toLocaleDateString([], { month: 'short', day: 'numeric' });
  const stamp = ms => date(ms) + ' · ' + time(ms);
  const count = (n, noun) => n + ' ' + noun + (n === 1 ? '' : 's');
  const log = el('agentLog');
  const view = el('agentView');
  const older = el('olderAgentCommits');
  const monitor = el('agentMonitor');
  const cancel = el('cancelMonitor');
  let sessions = [], saved = {}, selected = null, snapshot = '';
  let loading = false, confirming = false, pageToken = 0, offset = 0;

  function make(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined) node.textContent = text;
    return node;
  }

  function close() {
    pageToken++;
    selected = null;
    view.hidden = el('agentFooter').hidden = true;
    document.body.classList.remove('viewing-agent');
    document.querySelectorAll('.agent-link[aria-current]').forEach(btn => btn.removeAttribute('aria-current'));
  }
  function returnToFolders() {
    close();
    renderFolders().catch(error => alert(String(error)));
  }
  el('leaveAgent').onclick = returnToFolders;
  document.addEventListener('keydown', e => {
    if (e.key === 'Escape' && selected) {
      if (confirming) cancel.click();
      else returnToFolders();
    }
  });

  function navItem(s) {
    const link = make('button', 'agent-link');
    link.dataset.session = s.id;
    link.dataset.state = s.state;
    const label = make('span', 'agent-link-text');
    label.append(make('strong', '', project(s)));
    const detail = active(s) ? count(s.commits, 'commit') + (s.commits ? ' · ' + s.head.slice(0, 7) : '')
      : (date(s.updatedAt) === date(Date.now()) ? time(s.updatedAt) : date(s.updatedAt)) + ' · ' + count(s.commits, 'commit');
    label.append(make('span', '', detail));
    link.append(make('span', 'agent-dot'), label);
    link.title = [s.repo, s.summary, states[s.state]].join('\n');
    if (selected?.id === s.id) link.setAttribute('aria-current', 'true');
    link.onclick = () => select(s);
    return link;
  }

  function renderNav() {
    const live = sessions.filter(active);
    const recent = sessions.filter(s => !active(s));
    const focus = document.activeElement?.dataset.session;
    el('agentCount').textContent = live.length + ' live';
    el('agentCount').classList.toggle('has-live', !!live.length);
    el('agentList').replaceChildren(...live.map(navItem));
    el('agentRecent').hidden = !recent.length;
    el('recentCount').textContent = recent.length;
    el('recentList').replaceChildren(...recent.map(navItem));
    if (focus) Array.from(document.querySelectorAll('.agent-link'))
      .find(btn => btn.dataset.session === focus)?.focus({ preventScroll: true });
  }

  function renderFooter() {
    const s = selected;
    const enrolled = Object.hasOwn(saved, s.repo);
    const watching = sessions.some(r => r.repo === s.repo && active(r));
    const note = el('agentNote');
    monitor.hidden = enrolled || watching;
    cancel.hidden = !confirming;
    monitor.textContent = confirming ? 'Start monitoring' : 'Monitor folder…';
    note.classList.remove('agent-warning');
    if (confirming) note.textContent = 'Save this entire folder and automatically commit future edits when Auto-Git runs?';
    else if (enrolled && !saved[s.repo]) note.textContent = 'Paused in Monitored Folders';
    else if (enrolled && watching) note.textContent = 'Desktop monitoring will resume when the agent finishes.';
    else if (enrolled) note.textContent = 'Saved in Monitored Folders';
    else if (watching && !active(s)) note.textContent = 'Another session is watching this folder.';
    else if (watching) note.textContent = 'Agent only · Idle timeout ' + (s.idleSeconds % 60 ? s.idleSeconds + 's' : s.idleSeconds / 60 + ' min');
    else note.textContent = 'Session ended · Folder is no longer watched';
  }

  cancel.onclick = () => { confirming = false; renderFooter(); };
  monitor.onclick = async () => {
    if (!confirming) { confirming = true; renderFooter(); return; }
    const id = selected.id;
    monitor.disabled = cancel.disabled = true;
    try {
      await api.monitorAgentFolder(id);
      if (id === selected?.id) close();
      await renderFolders();
      await refresh();
    } catch (error) {
      if (id === selected?.id) {
        confirming = false;
        renderFooter();
        el('agentNote').classList.add('agent-warning');
        el('agentNote').textContent = String(error);
      }
    } finally {
      monitor.disabled = cancel.disabled = false;
    }
  };

  function commitRow(commit, index, s) {
    const row = make('details', 'agent-commit');
    row.dataset.hash = commit.hash;
    const header = make('summary');
    const label = make('span', 'agent-message');
    const paths = commit.paths || [];
    const repeated = index < s.commits && (commit.message === s.summary || commit.message === 'auto-git:');
    if (repeated && paths.length) {
      label.append(make('strong', '', paths[0]));
      if (paths.length > 1) {
        const extra = commit.fileCount > paths.length ? '  + ' + (commit.fileCount - paths.length) + ' more' : '';
        label.append(make('span', 'agent-files', paths.slice(1).join('  ·  ') + extra));
      }
      label.title = commit.message;
    } else {
      label.append(make('strong', '', commit.message));
      if (index < s.commits && paths.length) label.append(make('span', 'agent-files', paths.join('  ·  ')));
    }
    const hash = make('code', index < s.commits ? 'agent-hash' : '', commit.hash.slice(0, 7));
    hash.title = commit.hash;
    const when = make('time', '', commit.date
      ? (date(commit.date) === date(s.startedAt) ? time(commit.date) : date(commit.date)) : 'Latest');
    if (commit.date) when.title = new Date(commit.date).toLocaleString();
    header.append(hash, label, when);
    const pre = make('pre', 'agent-diff');
    row.append(header, pre);
    row.ontoggle = async () => {
      if (!row.open || (pre.hasChildNodes() && !pre.dataset.failed)) return;
      delete pre.dataset.failed;
      pre.textContent = 'Loading changes…';
      const waiting = setTimeout(() => {
        pre.textContent = 'Waiting for Git. Check for a macOS folder access prompt.';
      }, 2000);
      try {
        const diff = await api.agentDiff(s.id, commit.hash);
        const fragment = document.createDocumentFragment();
        for (const line of (diff || 'No file changes.').split('\n')) {
          const kind = line.startsWith('+') ? 'addition' : line.startsWith('-') ? 'deletion' : '';
          fragment.append(make('span', 'diff-line ' + kind, line + '\n'));
        }
        pre.replaceChildren(fragment);
      } catch (error) {
        pre.textContent = String(error);
        pre.dataset.failed = 'true';
      } finally {
        clearTimeout(waiting);
      }
    };
    return row;
  }

  // Session discovery never needs to open the repo. In particular, displaying
  // a watch must not prompt for access to a protected folder on app launch.
  function showActivity(s, preserve) {
    pageToken++;
    const expanded = new Map();
    if (preserve) log.querySelectorAll('details[open]').forEach(row => expanded.set(row.dataset.hash, row));
    const entries = s.agentCommits?.length ? s.agentCommits : s.commits ? [{
      hash: s.head, paths: s.latestPaths.slice(0, 3), fileCount: s.latestPaths.length
    }] : [];
    log.replaceChildren(...entries.map((entry, i) => expanded.get(entry.hash)
      || commitRow({ ...entry, message: s.summary }, i, s)));
    if (!entries.length) log.append(make('p', 'agent-muted', active(s)
      ? 'Waiting for the first automatic commit.' : 'No automatic commits in this session.'));
    offset = entries.length;
    older.hidden = false;
    older.disabled = false;
    older.textContent = offset < s.commits ? 'Load earlier commits' : 'Browse prior history';
  }

  older.onclick = async () => {
    const token = ++pageToken;
    const s = selected;
    older.disabled = true;
    older.textContent = 'Opening repository…';
    log.querySelector('.agent-warning')?.remove();
    const waiting = setTimeout(() => {
      if (token === pageToken) older.textContent = 'Waiting for Git. Check for a macOS folder access prompt.';
    }, 2000);
    try {
      const result = await api.agentHistory(s.id, offset);
      if (token !== pageToken) return;
      result.commits.forEach(commit => {
        if (offset === s.commits) log.append(make('div', 'agent-before', 'Before this session'));
        log.append(commitRow(commit, offset++, s));
      });
      older.hidden = !result.more;
      older.textContent = 'Load earlier commits';
    } catch (error) {
      if (token === pageToken) {
        log.append(make('p', 'agent-warning', String(error)));
        older.textContent = 'Retry history';
      }
    } finally {
      clearTimeout(waiting);
      if (token === pageToken) older.disabled = false;
    }
  };

  function select(s) {
    const changed = selected?.id !== s.id;
    const reload = changed || selected.head !== s.head;
    selected = s;
    if (changed || sessions.some(r => r.repo === s.repo && active(r))) confirming = false;
    document.body.classList.add('viewing-agent');
    view.hidden = el('agentFooter').hidden = false;
    if (changed) {
      view.scrollTop = 0;
      el('agentScope').open = false;
    }
    if (!active(s)) el('agentRecent').open = true;
    document.querySelectorAll('.agent-link').forEach(button => {
      if (button.dataset.session === s.id) button.setAttribute('aria-current', 'true');
      else button.removeAttribute('aria-current');
    });
    const status = el('agentStatus');
    status.dataset.state = s.state;
    status.replaceChildren(make('span', 'agent-dot'), make('strong', '', states[s.state]),
      make('span', '', 'Started ' + stamp(s.startedAt)));
    el('agentName').textContent = project(s);
    el('agentPath').textContent = s.repo;
    el('agentTask').textContent = s.summary;
    const stats = el('agentStats');
    stats.replaceChildren(make('strong', '', count(s.commits, 'automatic commit')));
    if (s.commits) stats.append(make('span', '', 'Latest'), make('code', '', s.head.slice(0, 7)));
    if (!active(s)) stats.append(make('span', '', (s.state === 'interrupted' ? 'Last seen ' : 'Ended ') + time(s.updatedAt)));
    const scope = s.only.length ? count(s.only.length, 'watched path') : 'All eligible files';
    el('agentPathsLabel').textContent = scope + (s.preexisting ? ' · ' + s.preexisting + ' already changed and excluded' : '');
    el('agentPaths').replaceChildren(...(s.only.length ? s.only : ['Entire worktree']).map(p => make('code', '', p)));
    renderFooter();
    if (reload) showActivity(s, !changed);
  }

  async function refresh(initial = false, noFolder = false) {
    if (loading) return;
    loading = true;
    try {
      const data = await api.agentSessions();
      el('agentProblem').hidden = true;
      el('agentNav').hidden = !data.sessions.length;
      const next = JSON.stringify(data);
      if (next === snapshot) return;
      snapshot = next;
      sessions = data.sessions;
      saved = data.saved;
      renderNav();
      if (selected) {
        const updated = sessions.find(r => r.id === selected.id);
        if (updated) select(updated);
        else returnToFolders();
      } else if (initial && sessions.length && (active(sessions[0]) || noFolder)) {
        select(sessions[0]);
      }
    } catch (error) {
      el('agentNav').hidden = el('agentProblem').hidden = false;
      el('agentProblem').textContent = 'Cannot refresh agent sessions. ' + String(error);
    } finally {
      loading = false;
    }
  }

  return {
    close, isOpen: () => !!selected,
    async start(noFolder) {
      await refresh(true, noFolder);
      const timer = setInterval(() => { if (!document.hidden) refresh(); }, 2000);
      window.addEventListener('focus', () => refresh());
      window.addEventListener('beforeunload', () => clearInterval(timer), { once: true });
    }
  };
};
