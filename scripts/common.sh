# Shared settings for the diary scripts. Source, don't run.
set -euo pipefail
PI_HOST="${PI_HOST:-pi}"
REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
