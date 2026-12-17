#!/usr/bin/env sh
# Build the Svelte SPA into ui/build (served by routerchatd at /routerchat/).
set -eu
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$REPO_ROOT/ui"
# This shell may have NODE_ENV=production; force dev deps so svelte/vite exist.
if [ ! -d node_modules/@sveltejs/kit ] || [ ! -d node_modules/svelte ]; then
  NODE_ENV=development npm ci --include=dev --no-audit --no-fund
fi
npm run build
echo "==> UI built at $REPO_ROOT/ui/build"
