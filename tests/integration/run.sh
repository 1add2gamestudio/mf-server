#!/bin/sh
# Local multi-process integration test for mf-server (no docker needed).
# Starts one hbbs and three hbbr (hk, us, uk) on loopback ports, then checks:
#   - hbbr refuses to start without a key
#   - /healthz and /metrics on hbbs and hbbr
#   - metrics bind only to 127.0.0.1
#   - region selection through the real hbbs console (tg command) with the GeoIP db
#   - relay down: hbbs drops it (relays_alive) and selection falls back
# Usage: tests/integration/run.sh            (needs config/dbip-country-lite.mmdb,
#                                              fetched by scripts/fetch-geoip.sh)
set -u

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
CARGO="${CARGO:-cargo}"
BIN="$ROOT/target/debug"
DB="$ROOT/config/dbip-country-lite.mmdb"
WORK="$(mktemp -d "${TMPDIR:-/tmp}/mf-integ.XXXXXX")"
PIDS=""
FAILS=0
PASSES=0

cleanup() {
  for p in $PIDS; do kill "$p" 2>/dev/null; done
  wait 2>/dev/null
  if [ "$FAILS" -eq 0 ]; then rm -rf "$WORK"; else echo "logs kept in $WORK"; fi
}
trap cleanup EXIT INT TERM

ok()   { PASSES=$((PASSES + 1)); echo "PASS: $1"; }
fail() { FAILS=$((FAILS + 1));   echo "FAIL: $1"; }
check() { # check "<name>" <command...>
  name="$1"; shift
  if "$@"; then ok "$name"; else fail "$name"; fi
}

if [ ! -f "$DB" ]; then
  echo "missing $DB; run: sh scripts/fetch-geoip.sh config"
  exit 2
fi

echo "== build"
(cd "$ROOT" && $CARGO build --bins) || { echo "build failed"; exit 2; }

HBBS_PORT=31116          # nat/console 31115, websocket 31118
HK_PORT=32117; US_PORT=33117; UK_PORT=34117
M_HBBS=39115; M_HK=39117; M_US=39127; M_UK=39137

metric() { # metric <port> <name-prefix> -> value of the first matching sample
  curl -s --max-time 3 "http://127.0.0.1:$1/metrics" | awk -v n="$2" 'index($0,n)==1 && $0 !~ /^#/ {print $NF; exit}'
}
console() { # console "<cmd>" -> reply from the hbbs loopback console
  printf '%s' "$1" | nc -w 2 127.0.0.1 $((HBBS_PORT - 1))
}
wait_port() { # wait_port <port> : poll /healthz up to ~10s
  i=0
  while [ $i -lt 20 ]; do
    curl -fs --max-time 1 "http://127.0.0.1:$1/healthz" >/dev/null 2>&1 && return 0
    i=$((i + 1)); sleep 0.5
  done
  return 1
}

echo "== hbbr refuses to start without a key"
mkdir -p "$WORK/nokey" && cd "$WORK/nokey" || exit 2
env -u KEY "$BIN/hbbr" -p 35117 > out.log 2>&1 &
pid=$!; PIDS="$PIDS $pid"
i=0; while kill -0 "$pid" 2>/dev/null && [ $i -lt 20 ]; do sleep 0.5; i=$((i + 1)); done
if kill -0 "$pid" 2>/dev/null; then
  fail "hbbr without key is still running after 10 s"; kill "$pid" 2>/dev/null
else
  wait "$pid"; code=$?
  [ "$code" -ne 0 ] && ok "hbbr without key exits non-zero ($code)" || fail "hbbr without key exited 0"
  grep -q "refuses to start without a key" out.log && ok "hbbr prints the no-key reason" || fail "no-key reason missing"
fi

echo "== start hbbs"
mkdir -p "$WORK/hbbs" && cd "$WORK/hbbs" || exit 2
cat > "$WORK/relay-regions.toml" <<EOF
db_path = "$DB"

[[relay]]
addr = "127.0.0.1:$HK_PORT"
region = "hk"
[[relay]]
addr = "127.0.0.1:$US_PORT"
region = "us"
[[relay]]
addr = "127.0.0.1:$UK_PORT"
region = "uk"

[routes]
"hk-us" = ["hk", "us"]
"us-us" = ["us"]
"uk-us" = ["us", "uk"]
EOF
KEY=- METRICS_PORT=$M_HBBS RELAY_SERVERS="127.0.0.1:$HK_PORT,127.0.0.1:$US_PORT,127.0.0.1:$UK_PORT" \
  RELAY_REGIONS="$WORK/relay-regions.toml" "$BIN/hbbs" -p $HBBS_PORT > hbbs.log 2>&1 &
PIDS="$PIDS $!"
wait_port $M_HBBS && ok "hbbs /healthz up" || fail "hbbs /healthz not up (see $WORK/hbbs/hbbs.log)"
i=0; while [ ! -s "$WORK/hbbs/id_ed25519.pub" ] && [ $i -lt 20 ]; do sleep 0.5; i=$((i+1)); done
[ -s "$WORK/hbbs/id_ed25519.pub" ] && ok "hbbs generated its public key" || fail "no id_ed25519.pub"
PUBKEY="$(cat "$WORK/hbbs/id_ed25519.pub" 2>/dev/null)"

echo "== start hbbr hk/us/uk"
start_hbbr() { # start_hbbr <dir> <port> <metrics-port>
  mkdir -p "$WORK/$1" && cd "$WORK/$1" || exit 2
  KEY="$PUBKEY" METRICS_PORT=$3 "$BIN/hbbr" -p $2 > hbbr.log 2>&1 &
  PIDS="$PIDS $!"
  echo $! > "$WORK/$1.pid"
}
start_hbbr hk $HK_PORT $M_HK
start_hbbr us $US_PORT $M_US
start_hbbr uk $UK_PORT $M_UK
wait_port $M_HK && ok "hbbr hk /healthz up" || fail "hbbr hk not up"
wait_port $M_US && ok "hbbr us /healthz up" || fail "hbbr us not up"
wait_port $M_UK && ok "hbbr uk /healthz up" || fail "hbbr uk not up"

echo "== wait for hbbs relay health check (3 s interval)"
sleep 7
alive="$(metric $M_HBBS mf_hbbs_relays_alive)"
[ "$alive" = "3" ] && ok "hbbs sees 3 alive relays" || fail "relays_alive=$alive (expected 3)"

echo "== metrics bind to loopback only"
lsof -nP -iTCP:$M_HBBS -sTCP:LISTEN 2>/dev/null | grep -q "127.0.0.1:$M_HBBS" && ok "hbbs metrics on 127.0.0.1" || fail "hbbs metrics not on 127.0.0.1"
lsof -nP -iTCP:$M_HK -sTCP:LISTEN 2>/dev/null | grep -q "127.0.0.1:$M_HK" && ok "hbbr metrics on 127.0.0.1" || fail "hbbr metrics not on 127.0.0.1"

echo "== region selection (real GeoIP db, hbbs console tg)"
r_cn_us="$(console "tg 114.114.114.114 8.8.8.8")"
r_cn_us2="$(console "tg 114.114.114.114 8.8.8.8")"
r_cn_us3="$(console "tg 114.114.114.114 8.8.8.8")"
# three identical answers: round-robin over 3 relays could not give hk three times in a row
[ "$r_cn_us" = "\"127.0.0.1:$HK_PORT\"" ] && [ "$r_cn_us2" = "$r_cn_us" ] && [ "$r_cn_us3" = "$r_cn_us" ] \
  && ok "CN client + US server -> hk relay (3 consistent answers)" || fail "CN+US got $r_cn_us $r_cn_us2 $r_cn_us3"
r_us_us="$(console "tg 8.8.8.8 8.8.4.4")"
[ "$r_us_us" = "\"127.0.0.1:$US_PORT\"" ] && ok "US client + US server -> us relay" || fail "US+US got $r_us_us"
r_unk="$(console "tg 10.0.0.1 10.0.0.2")"
case "$r_unk" in
  "\"127.0.0.1:$HK_PORT\""|"\"127.0.0.1:$US_PORT\""|"\"127.0.0.1:$UK_PORT\"") ok "unresolvable IPs -> an alive relay (fallback)";;
  *) fail "unresolvable got $r_unk";;
esac

echo "== relay down: kill hk, hbbs must drop it and fall back"
kill "$(cat "$WORK/hk.pid")" 2>/dev/null
sleep 8
alive="$(metric $M_HBBS mf_hbbs_relays_alive)"
[ "$alive" = "2" ] && ok "hbbs drops the dead relay (alive=2)" || fail "relays_alive=$alive after kill (expected 2)"
r_fb="$(console "tg 114.114.114.114 8.8.8.8")"
[ "$r_fb" = "\"127.0.0.1:$US_PORT\"" ] && ok "hk down -> CN+US falls back to us" || fail "after kill got $r_fb"

echo "== healthz on hbbs and surviving hbbr"
curl -fs "http://127.0.0.1:$M_HBBS/healthz" | grep -q ok && ok "hbbs healthz body ok" || fail "hbbs healthz"
curl -fs "http://127.0.0.1:$M_US/metrics" | grep -q mf_hbbr_bytes_total && ok "hbbr metrics served" || fail "hbbr metrics"

echo
echo "RESULT: $PASSES passed, $FAILS failed"
[ "$FAILS" -eq 0 ]
