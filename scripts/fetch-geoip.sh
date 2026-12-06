#!/bin/sh
# Download the DB-IP Lite country database (CC BY 4.0, no account needed).
# Usage: scripts/fetch-geoip.sh [outdir]   (default: ./config)
set -eu
out="${1:-config}"
mkdir -p "$out"
ym="${DBIP_MONTH:-$(date -u +%Y-%m)}"
url="https://download.db-ip.com/free/dbip-country-lite-$ym.mmdb.gz"
tmp="$(mktemp)"
if ! curl -fsSL "$url" -o "$tmp"; then
  # the new month's file may not be published yet: try last month
  ym="$(date -u -d '1 month ago' +%Y-%m 2>/dev/null || date -u -v-1m +%Y-%m)"
  url="https://download.db-ip.com/free/dbip-country-lite-$ym.mmdb.gz"
  curl -fsSL "$url" -o "$tmp"
fi
gunzip -c "$tmp" > "$out/dbip-country-lite.mmdb"
rm -f "$tmp"
echo "Saved $out/dbip-country-lite.mmdb ($ym). IP Geolocation by DB-IP (https://db-ip.com), CC BY 4.0."
