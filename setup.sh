#!/usr/bin/env bash
# Hungry one-script setup helper.
# Installs Python deps, Camoucat browser, writes .env (key + geocoded addresses),
# builds the release binary, and optionally runs the one-time Uber Eats sign-in.
set -euo pipefail

cd "$(dirname "$0")"
ROOT="$PWD"

bold() { printf "\n\033[1;33m==> %s\033[0m\n" "$*"; }
ok() { printf "\033[1;32m%s\033[0m\n" "$*"; }
warn() { printf "\033[1;31m%s\033[0m\n" "$*" >&2; }

need() { command -v "$1" >/dev/null 2>&1; }

# ---------------------------------------------------------------- prerequisites
if ! need cargo; then
  if [ -f "$HOME/.cargo/env" ]; then
    # shellcheck disable=SC1091
    . "$HOME/.cargo/env"
  fi
fi
if ! need cargo; then
  read -r -p "Rust is required. Install Rust via rustup now? [Y/n] " answer
  if [[ "${answer:-Y}" =~ ^[Yy]$ ]]; then
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
    # shellcheck disable=SC1091
    . "$HOME/.cargo/env"
  fi
fi
if ! need cargo; then
  warn "Rust is still not available. Install it from https://rustup.rs and rerun ./setup.sh"
  exit 1
fi

if ! need uv; then
  read -r -p "uv is required for the Python scraper. Install uv now? [Y/n] " answer
  if [[ "${answer:-Y}" =~ ^[Yy]$ ]]; then
    curl -LsSf https://astral.sh/uv/install.sh | sh
    export PATH="$HOME/.local/bin:$PATH"
  fi
fi
if ! need uv; then
  warn "uv is still not available. Install it from https://docs.astral.sh/uv/ and rerun ./setup.sh"
  exit 1
fi

# ---------------------------------------------------------------- python deps
bold "Installing the Python scraper environment"
uv sync --project scraper

PYBIN="$ROOT/scraper/.venv/bin/python"
if [ ! -x "$PYBIN" ]; then
  warn "Python environment not found at $PYBIN"
  exit 1
fi

# ---------------------------------------------------------------- .env helpers
if [ ! -f .env ]; then
  cp .env.example .env
  chmod 600 .env
  echo "Created .env from .env.example"
fi
chmod 600 .env || true

env_get() {
  "$PYBIN" - "$1" <<'PY'
import pathlib, sys
key = sys.argv[1]
path = pathlib.Path(".env")
if not path.exists():
    sys.exit(0)
for line in path.read_text(encoding="utf-8").splitlines():
    if line.startswith(key + "="):
        print(line.split("=", 1)[1])
        break
PY
}

env_set() {
  "$PYBIN" - "$1" "$2" <<'PY'
import pathlib, sys
key, value = sys.argv[1], sys.argv[2]
path = pathlib.Path(".env")
lines = path.read_text(encoding="utf-8").splitlines() if path.exists() else []
out: list[str] = []
found = False
for line in lines:
    if line.startswith(key + "="):
        if not found:
            out.append(f"{key}={value}")
            found = True
        continue
    out.append(line)
if not found:
    out.append(f"{key}={value}")
path.write_text("\n".join(out) + "\n", encoding="utf-8")
PY
}

geocode() {
  "$PYBIN" - "$1" <<'PY'
import json, sys, urllib.parse, urllib.request

address = sys.argv[1].strip()
if not address:
    sys.exit(1)
url = "https://nominatim.openstreetmap.org/search?" + urllib.parse.urlencode(
    {"format": "json", "limit": 1, "q": address}
)
request = urllib.request.Request(url, headers={"User-Agent": "hungry-setup/1.0"})
try:
    with urllib.request.urlopen(request, timeout=20) as response:
        data = json.load(response)
except Exception as exc:
    print(f"Geocoding failed: {exc}", file=sys.stderr)
    sys.exit(1)
if not data:
    sys.exit(1)
print(data[0]["lat"], data[0]["lon"])
PY
}

prompt_secret() {
  local prompt="$1" answer
  read -r -s -p "$prompt: " answer
  echo >&2
  printf '%s' "$answer"
}

# ---------------------------------------------------------------- OpenRouter key
bold "OpenRouter API key"
current_key="$(env_get OPENROUTER_API_KEY || true)"
if [ -n "$current_key" ]; then
  echo "An OpenRouter API key is already saved in .env."
  new_key="$(prompt_secret "Press Enter to keep it, or paste a new key")"
  if [ -n "$new_key" ]; then
    env_set OPENROUTER_API_KEY "$new_key"
    ok "OpenRouter API key updated."
  else
    ok "Keeping the existing OpenRouter API key."
  fi
else
  while [ -z "${new_key:-}" ]; do
    new_key="$(prompt_secret "Paste your OpenRouter API key (https://openrouter.ai/keys)")"
    if [ -z "$new_key" ]; then
      echo "An OpenRouter API key is required."
    fi
  done
  env_set OPENROUTER_API_KEY "$new_key"
  ok "Saved OpenRouter API key to .env."
fi
env_set HUNGRY_MODEL "$(env_get HUNGRY_MODEL || true)"
if [ -z "$(env_get HUNGRY_MODEL || true)" ]; then
  env_set HUNGRY_MODEL "deepseek/deepseek-v4.1-flash-1214"
fi

# ---------------------------------------------------------------- addresses
configure_address() {
  local prefix="$1" default_label="$2"
  local label_key="HUNGRY_${prefix}_LABEL"
  local addr_key="HUNGRY_${prefix}_ADDRESS"
  local lat_key="HUNGRY_${prefix}_LAT"
  local lng_key="HUNGRY_${prefix}_LNG"
  local current_label current_addr current_lat current_lng addr answer coords lat lng

  current_label="$(env_get "$label_key" || true)"
  current_label="${current_label:-$default_label}"
  current_addr="$(env_get "$addr_key" || true)"
  current_lat="$(env_get "$lat_key" || true)"
  current_lng="$(env_get "$lng_key" || true)"

  echo
  echo "--- ${current_label} delivery address ---"
  if [ -n "$current_addr" ] && [ -n "$current_lat" ] && [ -n "$current_lng" ]; then
    read -r -p "Address [$current_addr] (Enter to keep, '-' to remove, or type a new one): " answer
    case "$answer" in
      "") echo "Keeping ${current_label}: $current_addr (lat $current_lat, lng $current_lng)"; return 0 ;;
      "-") env_set "$addr_key" ""; env_set "$lat_key" ""; env_set "$lng_key" ""; echo "Removed ${current_label} address."; return 0 ;;
      *) addr="$answer" ;;
    esac
  else
    if [ "$prefix" = "WORK" ]; then
      read -r -p "Add a second (Work) delivery address? Leave blank to skip: " addr
      [ -z "$addr" ] && { env_set "$addr_key" ""; env_set "$lat_key" ""; env_set "$lng_key" ""; return 0; }
    else
      while [ -z "${addr:-}" ]; do
        read -r -p "Home delivery address (e.g. 123 Main St, Your City, ST 12345): " addr
        [ -z "$addr" ] && echo "A Home address is required for Hungry to find restaurants."
      done
    fi
  fi

  while true; do
    if coords="$(geocode "$addr")"; then
      lat="${coords%% *}"
      lng="${coords#* }"
      echo "Geocoded to lat $lat, lng $lng"
      env_set "$label_key" "$current_label"
      env_set "$addr_key" "$addr"
      env_set "$lat_key" "$lat"
      env_set "$lng_key" "$lng"
      ok "Saved ${current_label} address."
      sleep 1 # Nominatim usage policy: max 1 request/second
      return 0
    fi
    warn "Could not geocode '$addr'. Check the address and try again."
    if [ "$prefix" = "WORK" ]; then
      read -r -p "Try another Work address (or leave blank to skip): " addr
      [ -z "$addr" ] && return 0
    else
      read -r -p "Try another Home address (or leave blank to skip): " addr
      [ -z "$addr" ] && return 0
    fi
  done
}

bold "Delivery addresses"
echo "Hungry needs coordinates for each address; setup geocodes them with OpenStreetMap."
configure_address HOME Home
configure_address WORK Work

current_tz="$(env_get HUNGRY_TIMEZONE || true)"
if [ -z "$current_tz" ]; then
  read -r -p "Optional browser timezone (IANA, e.g. America/Chicago). Leave blank to use system default: " tz
  if [ -n "$tz" ]; then
    env_set HUNGRY_TIMEZONE "$tz"
  fi
fi

if [ -z "$(env_get HUNGRY_HOME_ADDRESS || true)" ] && [ -z "$(env_get HUNGRY_WORK_ADDRESS || true)" ]; then
  warn "No delivery address configured — Hungry needs at least one address. Rerun ./setup.sh to add one."
fi
chmod 600 .env || true

# ---------------------------------------------------------------- Camoucat browser
bold "Checking Camoucat browser"
if (cd scraper && "$PYBIN" -m camoucat list 2>/dev/null | grep -q "v[0-9]"); then
  ok "Camoucat browser is already installed."
else
  echo "Downloading the Camoucat browser (~1.3 GB, one-time download)…"
  (cd scraper && "$PYBIN" -m camoucat fetch)
  ok "Camoucat browser installed."
fi

# ---------------------------------------------------------------- build
bold "Building Hungry (release)"
cargo build --release
ok "Build complete."

# ---------------------------------------------------------------- optional one-time Uber sign-in
if [ -t 0 ]; then
  echo
  read -r -p "Sign in to Uber Eats now for automated ordering (one-time window)? [y/N] " answer
  if [[ "${answer:-}" =~ ^[Yy]$ ]]; then
    if ./target/release/hungry login; then
      ok "Uber Eats sign-in saved."
    else
      warn "Uber Eats sign-in did not complete. You can retry later with ./target/release/hungry login"
    fi
  fi
fi

echo
ok "Setup complete!"
echo
echo "Start Hungry:"
echo "  ./target/release/hungry"
echo
echo "Useful commands:"
echo "  ./target/release/hungry login     # one-time Uber Eats sign-in (also available from the order screen)"
echo "  ./setup.sh                        # rerun to change your OpenRouter key or addresses"
echo "  cargo test                        # Rust tests"
echo "  (cd scraper && .venv/bin/python -m unittest discover -s tests -v)  # Python tests"
