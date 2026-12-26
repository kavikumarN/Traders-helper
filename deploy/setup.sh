#!/bin/bash
# Sets up the app on a Linux machine you already have, open only to your own devices.
# See "Run it on your Oracle machine" in the README.
#
# It checks the machine first, and stops before changing anything if something doesn't fit. It adds
# Docker, Tailscale and swap space only where they are missing. It never upgrades, restarts or removes
# anything else, and it opens no port. Safe to run again.

set -euo pipefail

APP=/opt/traders-helper
REPO=https://github.com/kavikumarN/traders-helper
SWAP=/swapfile-traders-helper
LOG=/var/log/traders-helper-build.log

stop() { echo; echo "Stopped: $*" >&2; exit 1; }
have() { command -v "$1" >/dev/null; }
mb() { awk -v key="$1:" '$1 == key { print int($2 / 1024) }' /proc/meminfo; }

# Everything is in functions, so a download that is cut short runs nothing.
main() {
  [ "$EUID" = 0 ] || stop "run this with sudo."
  export HOME=/root
  check_machine
  add_swap
  add_docker
  add_private_network
  start_app
}

check_machine() {
  echo "== Checking this machine"
  # shellcheck source=/dev/null
  . /etc/os-release
  case "$ID" in
    ubuntu) FAMILY=ubuntu ;;
    ol | rhel | centos | rocky | almalinux) FAMILY=redhat ;;
    *) stop "this script knows Ubuntu and Oracle Linux, not $PRETTY_NAME." ;;
  esac
  case "$(uname -m)" in x86_64 | aarch64) ;; *) stop "the app runs on Intel, AMD or 64-bit Arm, not $(uname -m)." ;; esac

  MEMORY=$(mb MemTotal)
  local free disk
  free=$(mb MemAvailable)
  disk=$(df -m --output=avail /var/lib | tail -1 | tr -d ' ')
  echo "$PRETTY_NAME, $(uname -m), $MEMORY MB of memory ($free MB free), $disk MB of free disk"
  [ "$MEMORY" -ge 900 ] || stop "it needs a machine with at least 1 GB of memory."
  [ "$free" -ge 350 ] || stop "only $free MB of memory is free, and the app needs about 350 MB. Something else here is using it."

  if [ -d "$APP/.git" ]; then
    [ "$disk" -ge 4000 ] || stop "an update needs 4 GB of free disk. 'sudo docker system df' shows what Docker uses."
    return
  fi
  [ "$disk" -ge 12000 ] || stop "the first build needs 12 GB of free disk."
  [ ! -e "$APP" ] || stop "$APP already exists and isn't this app."
  if (exec 3<> /dev/tcp/127.0.0.1/8787) 2>/dev/null; then stop "another program already uses port 8787."; fi
  if have tailscale && tailscale serve status 2>/dev/null | grep -q https://; then
    stop "Tailscale already serves another app here, and this one would replace it."
  fi
  if have docker; then
    { docker compose version && docker buildx version; } >/dev/null 2>&1 ||
      stop "Docker is here without its compose and buildx plugins. Add those the way Docker was installed, then run this again."
    local version
    version=$(docker version --format '{{.Server.Version}}' 2>/dev/null) || stop "Docker is installed but isn't running."
    [ "${version%%.*}" -ge 25 ] || stop "Docker $version is too old. The app needs version 25 or newer."
  elif [ "$FAMILY" = redhat ] && { rpm -q podman || rpm -q runc; } >/dev/null; then
    stop "this machine has Podman or runc, which clash with Docker. If nothing uses them, run 'sudo dnf remove podman runc' and try again."
  fi
}

# Building the app needs up to about 3 GB for a few minutes.
add_swap() {
  [ $((MEMORY + $(mb SwapTotal))) -lt 4500 ] || return 0
  echo "== Adding 4 GB of swap space for the build"
  if [ ! -e "$SWAP" ]; then
    (umask 077 && dd if=/dev/zero of="$SWAP.new" bs=1M count=4096 status=none)
    mkswap "$SWAP.new" >/dev/null
    mv "$SWAP.new" "$SWAP"
  fi
  grep -q "^$SWAP " /etc/fstab || echo "$SWAP none swap sw,nofail 0 0" >> /etc/fstab
  swapon "$SWAP"
}

add_docker() {
  have docker && have git && return
  echo "== Installing Docker and Git"
  if [ "$FAMILY" = ubuntu ]; then
    # Without the second setting, Ubuntu may restart other services after an install.
    export DEBIAN_FRONTEND=noninteractive NEEDRESTART_SUSPEND=1
    local packages=(git)
    have docker || packages+=(docker.io docker-buildx docker-compose-v2)
    apt-get -o DPkg::Lock::Timeout=600 update -q
    apt-get -o DPkg::Lock::Timeout=600 install -yq --no-upgrade "${packages[@]}"
  else
    have git || dnf install -yq git-core
    if ! have docker; then
      curl -fsSL --retry 5 https://download.docker.com/linux/centos/docker-ce.repo -o /etc/yum.repos.d/docker-ce.repo
      dnf install -yq docker-ce docker-ce-cli containerd.io docker-buildx-plugin docker-compose-plugin
      systemctl enable --now docker
    fi
  fi
}

add_private_network() {
  echo "== Private network"
  have tailscale || curl -fsSL --retry 5 https://tailscale.com/install.sh | sh
  if ! tailscale ip -4 >/dev/null 2>&1; then
    echo "Open the link below in your browser and sign in. Use the same account on your phone."
    # The name appears in public certificate logs, so it says nothing about trading.
    tailscale up --ssh --accept-dns=false --hostname=desk
  fi
  HOST=$(tailscale status --json --peers=false | sed -n 's/^ *"DNSName": "\(.*\)\.",$/\1/p')
  [ -n "$HOST" ] || stop "turn on MagicDNS at https://login.tailscale.com/admin/dns, then run this again."
  # Only your own devices can open this address. Tailscale also gets and renews its certificate.
  echo "If a link appears below, open it and allow HTTPS."
  tailscale serve --bg 8787
}

start_app() {
  echo "== Building the app"
  [ -d "$APP/.git" ] || git clone -q "$REPO" "$APP"
  cd "$APP"
  git pull -q --ff-only
  echo "PRIVATE_HOST=$HOST" > .env
  # With little memory, compile one file at a time.
  [ "$MEMORY" -ge 1800 ] || export CARGO_BUILD_JOBS=1
  echo "This can take 10 minutes to over an hour, depending on the machine. It carries on if you"
  echo "disconnect. Run the same command again later to see the result."
  # In its own session, so closing the browser tab or losing signal doesn't stop it.
  # The lock makes a second run wait for the first.
  setsid flock /run/traders-helper.lock docker compose up -d --build --wait --wait-timeout 300 > "$LOG" 2>&1 < /dev/null &
  local build=$! dots=0
  while kill -0 "$build" 2>/dev/null; do
    sleep 1
    dots=$((dots + 1))
    [ $((dots % 20)) -ne 0 ] || printf .
  done
  echo
  wait "$build" || { tail -15 "$LOG" >&2; stop "the app didn't start. The full log is in $LOG."; }

  echo
  echo "Ready. On a device signed in to your Tailscale account, open:"
  echo "    https://$HOST"
  echo "In Alice Blue's developer portal, set:"
  echo "    Redirect URL   https://$HOST/api/alice-blue/callback"
  echo "    Static IP      $(curl -4 -fsS --max-time 10 https://checkip.amazonaws.com || echo "this machine's public IP, shown in the Oracle console")"
}

main "$@"
