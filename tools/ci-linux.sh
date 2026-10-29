#!/usr/bin/env bash
# CI (Linux): build the app and capture a real window screenshot.
# Expects to run under Xvfb (see .github/workflows-updates/check.yml).
# Results: .ci/shots/gallery.png + .ci/shots.log
set -u
cd "$(dirname "$0")/.." || exit 1

mkdir -p .ci/shots
LOG=.ci/shots.log
{
  echo "== Labs Hub Linux shots $(date -u '+%Y-%m-%d %H:%M:%S') =="
  echo "commit: $(git rev-parse HEAD 2>/dev/null)"
  rustc --version
  cargo --version
} > "$LOG"

echo "-- build --" >> "$LOG"
cargo build >> "$LOG" 2>&1
echo "build exit: $?" >> "$LOG"

# Isolated HOME with two demo projects so the gallery is not empty.
export HOME="$PWD/.ci/home"
mkdir -p "$HOME/LabsHub/demo-static" "$HOME/LabsHub/demo-node"
cat > "$HOME/LabsHub/demo-static/index.html" <<'HTML'
<!doctype html><title>Demo Static</title><h1>Demo Static</h1>
HTML
cat > "$HOME/LabsHub/demo-node/package.json" <<'JSON'
{ "name": "demo-node", "version": "0.1.0", "scripts": { "dev": "node server.js" } }
JSON

echo "-- screenshot --" >> "$LOG"
LIBGL_ALWAYS_SOFTWARE=1 ./target/debug/LabsHub \
  --screenshot .ci/shots/gallery.png --frames 150 --size 1320x860 >> "$LOG" 2>&1
echo "app exit: $?" >> "$LOG"
ls -la .ci/shots/ >> "$LOG" 2>&1
