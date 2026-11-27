#!/usr/bin/env bash
# Set or change the diary login password (prompts on your terminal). Signs out all devices.
source "$(dirname "$0")/common.sh"
ssh -t "$PI_HOST" sudo -u diary /usr/local/bin/diary set-password --db /var/lib/diary/diary.db
