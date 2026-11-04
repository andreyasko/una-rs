#!/bin/sh
# The same request to UNA PHP and una-rs: a guest asks for the home page with
# its blocks, as NEO does. Usage:
#   UNA_API_KEY=... ./compare.sh http://localhost:8088 http://127.0.0.1:8080
# UNA's key is the one NEO's server sends (`UNA_API_KEY` in NEO's .env.local).
set -eu
UNA=${1:-http://localhost:8088}
RS=${2:-http://127.0.0.1:8080}
N=${REQUESTS:-2000}
C=${CONCURRENCY:-20}
report() {
  awk '/Requests per second/ {rps=$4} /^ +50%/ {p50=$2} /^ +99%/ {p99=$2} /Document Length/ {len=$3}
       /Non-2xx/ {bad=$3} /Failed requests/ {failed=$3}
       END {printf "%8s req/s   p50 %3s ms   p99 %3s ms   %6s bytes   failed %s, non-2xx %s\n", rps, p50, p99, len, failed, bad+0}'
}
printf '%-8s' "UNA PHP"
ab -q -n "$N" -c "$C" -H "Authorization: Bearer ${UNA_API_KEY:?set UNA_API_KEY}" \
  "$UNA/api.php?r=system/get_page_by_request/TemplServicePages&params[]=home" 2>/dev/null | report
printf '%-8s' "una-rs"
ab -q -n "$N" -c "$C" "$RS/api/v1/layout/resolve?path=/" 2>/dev/null | report
