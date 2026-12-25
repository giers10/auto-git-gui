import { execFileSync } from 'node:child_process';
import { cp, mkdir, rm } from 'node:fs/promises';
import path from 'node:path';

const root = process.cwd();
const out = path.join(root, 'dist-tauri');

await rm(out, { recursive: true, force: true });
await mkdir(out, { recursive: true });

for (const file of ['index.html', 'settings.html', 'renderer.js', 'animeCat.js', 'tauriBridge.js', 'agentSessions.js', 'agentSessions.css']) {
  await cp(path.join(root, file), path.join(out, file));
}

await cp(path.join(root, 'assets'), path.join(out, 'assets'), { recursive: true });

// Ship the stylesheet with the WebView, including classes used by the renderer.
execFileSync(process.execPath, [
  'node_modules/tailwindcss/lib/cli.js', '--content', './index.html,./renderer.js,./animeCat.js',
  '--minify', '-o', path.join(out, 'app.css')
], { stdio: 'inherit' });
