# The Diary

A personal diary organised by topic. Each topic is a column, and each entry is dated automatically, so you can look back and see how something in your life has progressed. There is also a Notes column for general insights.

The **To-do** page (switch to it from the top bar) sorts tasks into the urgent/important matrix: Do first, Schedule, Delegate and Eliminate. Each task can have an optional deadline. When you tick a task off it moves to **Done**. When you decide not to do it, it moves to **Didn't do**, where you can add an optional reason. Either kind can be reopened. Each quadrant has its own "+ Add" box, so you can add a task straight into it.

Every list can be rearranged by dragging the ⠿ handle (mouse or touch): notes, entries within a topic and between topics, the topic columns themselves, and to-dos within a quadrant, between quadrants, and into or out of Done and Didn't do. Topic timelines always stay in date order.

- **Frontend:** Leptos (CSR, WASM), built with `trunk`
- **Backend:** Axum and SQLite (rusqlite). The frontend is embedded into the one binary.
- **Runs on:** the Pi, as the `diary.service` systemd unit on `127.0.0.1:7778`
- **Access:** Caddy on `:8443` (HTTPS) proxies to the app, which requires a **password login**.
  - The password is stored only as an argon2 hash.
  - Logging in gives a 90-day session cookie (HttpOnly, Secure, SameSite=Strict).
  - After 5 wrong attempts, an IP is locked out for 15 minutes.
  - Changing the password signs out every device.

## URLs
- Home: https://pi.local:8443. It's also linked from the Pi home page at https://pi.local (the `pi-home` project, which owns the main Caddyfile).
- Away (Tailscale on): `https://<pi>.<tailnet>.ts.net:8443`. After setup, `scripts/setup-tailscale.sh` prints the exact URL.


## Day-to-day
| Task | Command |
|---|---|
| Deploy a new version | `./scripts/deploy.sh` |
| Set or change the password | `./scripts/set-password.sh` |
| Run locally | `cargo run -p server -- serve` (port 7778) and `cd frontend && trunk serve` (port 8080, proxies `/api`) |
| Tests | `cargo test` |

## Phone
Open the URL in Safari and log in. Let iCloud Keychain save the password, and after that Face ID fills it in.

To avoid a certificate warning, the phone has to trust the mkcert root (`$(mkcert -CAROOT)/rootCA.pem`):
1. AirDrop the file to the phone.
2. Install it from Settings → Profile Downloaded.
3. Enable it under Settings → General → About → Certificate Trust Settings.

## On the Pi
- Data lives in `/var/lib/diary/diary.db`. Daily backups go to `/var/lib/diary/backups/` (30 kept), run by `diary-backup.timer` at 03:30.
- Caddy config: `/etc/caddy/diary.caddy` (from `deploy/diary.caddy`), imported from the main Caddyfile.
- Logs: `journalctl -u diary`

## First-time setup (already done)
`setup-pi.sh`, then `deploy.sh`, then `set-password.sh`, then (optionally) `setup-tailscale.sh`.

## License

Copyright © 2026 Daniel Grayling. All rights reserved. This is proprietary software: see [LICENSE](LICENSE). It is provided as is, without warranty, and the author accepts no liability for its use.
