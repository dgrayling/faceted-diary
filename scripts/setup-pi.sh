#!/usr/bin/env bash
# One-time Pi setup: service user, data dir, systemd units. Safe to re-run.
source "$(dirname "$0")/common.sh"
cd "$REPO"
scp -q deploy/diary.service deploy/diary-backup.service deploy/diary-backup.timer deploy/diary.caddy "$PI_HOST:/tmp/"
ssh "$PI_HOST" 'set -e
  id diary >/dev/null 2>&1 || sudo useradd --system --home-dir /var/lib/diary --shell /usr/sbin/nologin diary
  sudo install -d -m 700 -o diary -g diary /var/lib/diary /var/lib/diary/backups
  for u in diary.service diary-backup.service diary-backup.timer; do
    sudo install -m 644 /tmp/$u /etc/systemd/system/$u && rm /tmp/$u
  done
  sudo systemctl daemon-reload
  sudo systemctl enable diary.service diary-backup.timer
  sudo systemctl start diary-backup.timer
  sudo install -m 640 -o root -g caddy /tmp/diary.caddy /etc/caddy/diary.caddy && rm /tmp/diary.caddy
  sudo rm -rf /etc/caddy/diary   # old client-cert allow-list, no longer used
  grep -q "^import /etc/caddy/diary.caddy" /etc/caddy/Caddyfile || \
    printf "\nimport /etc/caddy/diary.caddy\n" | sudo tee -a /etc/caddy/Caddyfile >/dev/null
  sudo caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile 2>&1 | tail -1
  sudo systemctl reload caddy'
echo "Pi setup done. Now: ./scripts/deploy.sh, then set the password:"
echo "  ssh -t $PI_HOST sudo -u diary diary set-password --db /var/lib/diary/diary.db"
