#!/bin/bash
# Saves a backup of the database and copies it to a bucket outside this machine.
#
#   sudo deploy/backup.sh 'https://…/o/'   save the bucket's upload address, back up now, then every day at 16:30 IST
#   sudo deploy/backup.sh                  back up now

set -euo pipefail

ADDRESS=/etc/traders-helper/backup-address
FOLDER=/var/backups/traders-helper

main() {
  [ "$EUID" = 0 ] || { echo "Run this with sudo." >&2; exit 1; }
  umask 077
  cd "$(dirname "$(readlink -f "$0")")/.."

  local address="${1:-}"
  if [ -n "$address" ]; then
    [[ "$address" =~ ^https://[^[:space:]\"\\]+/o/$ ]] || { echo "The address must start with https:// and end with /o/" >&2; exit 1; }
  else
    address=$(cat "$ADDRESS" 2>/dev/null) || { echo "Give the bucket's upload address the first time." >&2; exit 1; }
  fi

  local name file
  name="traders-$(TZ=Asia/Kolkata date +%F-%H%M).dump"
  file="$FOLDER/$name"
  mkdir -p "$FOLDER"
  docker compose exec -T db pg_dump -U trader -Fc traders_helper > "$file.part"
  # Reads the whole file back, so a broken backup is never kept as a good one.
  docker compose exec -T db pg_restore -f /dev/null < "$file.part"
  mv "$file.part" "$file"
  # The address works like a password, so it goes in through stdin, where other programs can't see it.
  printf 'url = "%s%s"\n' "$address" "$name" |
    curl -K - --fail --silent --show-error --retry 5 --upload-file "$file"
  find "$FOLDER" -name 'traders-*' -mtime +7 -delete
  echo "Copied $name to your bucket."

  if [ -n "${1:-}" ]; then
    mkdir -p "$(dirname "$ADDRESS")"
    printf '%s' "$address" > "$ADDRESS"
    every_day
  fi
}

every_day() {
  umask 022
  cat > /etc/systemd/system/traders-backup.service <<UNIT
[Unit]
Description=Back up Traders Helper
Wants=network-online.target
After=network-online.target docker.service

[Service]
Type=oneshot
ExecStart=/bin/bash $PWD/deploy/backup.sh
UNIT
  cat > /etc/systemd/system/traders-backup.timer <<UNIT
[Unit]
Description=Back up Traders Helper after the market closes

[Timer]
OnCalendar=*-*-* 16:30:00 Asia/Kolkata
Persistent=true

[Install]
WantedBy=timers.target
UNIT
  systemctl daemon-reload
  systemctl enable --now traders-backup.timer
  echo "It will do this every day at 16:30 India time."
}

main "$@"
