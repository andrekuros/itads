#!/usr/bin/env sh
# Builds the web UI, then the itads binary that embeds it.
set -e
cd "$(dirname "$0")/ui"
[ -d node_modules ] || npm install
npm run build
cd ..
cargo build --release
echo "→ target/release/itads"
