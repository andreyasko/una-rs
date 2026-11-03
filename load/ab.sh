#!/bin/sh
# Quick throughput check with Apache Bench. Usage:
#   ./ab.sh http://127.0.0.1:8080 seed1234@example.test
# Use an IP address: ab tries IPv6 for `localhost` and counts refused
# connections as successful requests.
set -eu
BASE=${1:-http://127.0.0.1:8080}
EMAIL=${2:-seed1234@example.test}
TOKEN=$(curl -s -X POST "$BASE/api/v1/auth/login" -H 'Content-Type: application/json' \
  -d "{\"email\":\"$EMAIL\",\"password\":\"password\",\"client\":\"native\"}" |
  sed -n 's/.*"token":"\([^"]*\)".*/\1/p')
[ -n "$TOKEN" ] || { echo "sign-in failed" >&2; exit 1; }
for path in feeds/home feeds/for-you feeds/public feeds/hot; do
  printf '%-16s' "$path"
  ab -q -n "${REQUESTS:-2000}" -c "${CONCURRENCY:-20}" -H "Authorization: Bearer $TOKEN" "$BASE/api/v1/$path" 2>/dev/null |
    awk '/Requests per second/ {rps=$4} /^ +50%/ {p50=$2} /^ +99%/ {p99=$2} /Document Length/ {len=$3}
         /Non-2xx/ {bad=$3} /Failed requests/ {failed=$3}
         END {printf "%8s req/s   p50 %3s ms   p99 %3s ms   %6s bytes   failed %s, non-2xx %s\n", rps, p50, p99, len, failed, bad+0}'
done
