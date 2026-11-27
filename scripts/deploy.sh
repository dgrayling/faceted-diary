#!/usr/bin/env bash
# Build frontend + aarch64 server and install/restart on the Pi.
source "$(dirname "$0")/common.sh"
cd "$REPO"
(cd frontend && trunk build --release)
cargo zigbuild --release --target aarch64-unknown-linux-gnu.2.36 -p server
BIN=target/aarch64-unknown-linux-gnu/release/diary
scp -q "$BIN" "$PI_HOST:/tmp/diary.new"
ssh "$PI_HOST" 'set -e
  sudo install -m 755 -o root -g root /tmp/diary.new /usr/local/bin/diary
  rm /tmp/diary.new
  sudo systemctl restart diary
  sleep 1
  systemctl is-active diary'
echo "Deployed."
