#!/bin/zsh
set -euo pipefail
cd "${0:A:h}"
export PATH="$HOME/.cargo/bin:$HOME/.nvm/current/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
for name in cargo git node npm; do
    command -v "$name" >/dev/null || { echo "Install $name and try again."; exit 1; }
done
[[ -f node_modules/tailwindcss/lib/cli.js ]] || npm ci --no-audit --no-fund
node scripts/prepare-tauri-frontend.mjs
cargo build --manifest-path src-tauri/Cargo.toml --release --locked --target-dir "$PWD/src-tauri/target"
bin="${AUTO_GIT_BIN_DIR:-$HOME/.local/bin}"
mkdir -p "$bin"
stage=$(mktemp -d "$bin/.auto-git-install.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
install -m 755 src-tauri/target/release/auto-git "$stage/auto-git-agent"
"$stage/auto-git-agent" --help
mv -f "$stage/auto-git-agent" "$bin/auto-git-agent"
echo "Installed $bin/auto-git-agent"
