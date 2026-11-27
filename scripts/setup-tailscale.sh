#!/usr/bin/env bash
# Install Tailscale on the Pi (official apt repo), log in, then reissue the Pi's
# mkcert server cert so it is also valid for the Tailscale name and IP.
# Run from the Mac:  ./scripts/setup-tailscale.sh
source "$(dirname "$0")/common.sh"

ssh "$PI_HOST" 'set -e
  if ! command -v tailscale >/dev/null; then
    . /etc/os-release
    curl -fsSL "https://pkgs.tailscale.com/stable/debian/$VERSION_CODENAME.noarmor.gpg" | sudo tee /usr/share/keyrings/tailscale-archive-keyring.gpg >/dev/null
    curl -fsSL "https://pkgs.tailscale.com/stable/debian/$VERSION_CODENAME.tailscale-keyring.list" | sudo tee /etc/apt/sources.list.d/tailscale.list >/dev/null
    sudo apt-get update -qq && sudo apt-get install -y -qq tailscale
  fi'

if ! ssh "$PI_HOST" 'tailscale status >/dev/null 2>&1'; then
  echo ">>> Open the login URL below in your browser to add the Pi to your tailnet:"
  ssh "$PI_HOST" 'sudo tailscale up'
fi

TS_DNS="$(ssh "$PI_HOST" "tailscale status --json" | python3 -c 'import json,sys; print(json.load(sys.stdin)["Self"]["DNSName"].rstrip("."))')"
TS_IP="$(ssh "$PI_HOST" 'tailscale ip -4')"
echo "Tailscale name: $TS_DNS ($TS_IP)"

STAGE="$(mktemp -d)"; trap 'rm -rf "$STAGE"' EXIT
mkcert -cert-file "$STAGE/pi.crt" -key-file "$STAGE/pi.key" pi.local pi 192.168.4.3 "$TS_DNS" "$TS_IP"
scp -q "$STAGE/pi.crt" "$STAGE/pi.key" "$PI_HOST:/tmp/"
ssh "$PI_HOST" 'set -e
  sudo install -m 644 -o root -g caddy /tmp/pi.crt /etc/caddy/certs/pi.crt
  sudo install -m 640 -o root -g caddy /tmp/pi.key /etc/caddy/certs/pi.key
  rm /tmp/pi.crt /tmp/pi.key
  sudo systemctl reload caddy'
echo
echo "Done. Diary is now at:"
echo "  home:     https://pi.local:8443"
echo "  anywhere: https://$TS_DNS:8443   (with Tailscale on)"
