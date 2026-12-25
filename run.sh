#!/bin/zsh
set -euo pipefail
cd "${0:A:h}"
export PATH="$HOME/.cargo/bin:$HOME/.nvm/current/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
if [[ ! -x node_modules/.bin/tauri || ! -f node_modules/tailwindcss/lib/cli.js || package-lock.json -nt node_modules/.package-lock.json ]]; then
  npm ci --no-audit --no-fund
fi
node scripts/prepare-tauri-frontend.mjs
exec node_modules/.bin/tauri dev "$@"
