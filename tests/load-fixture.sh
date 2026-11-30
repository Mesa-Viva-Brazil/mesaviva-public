#!/bin/sh
# Load the demo restaurant activity into the LOCAL D1 (wrangler dev), shifted forward so it
# always covers the last 28 days. Shifts in whole 14-day steps: the switchback schedule
# (3D on/off by day, flipping weekly) repeats every 14 days, so arms stay consistent.
#   sh tests/load-fixture.sh
set -e
cd "$(dirname "$0")/.."
F=tests/fixtures/demo.sql
EXP=$(head -1 "$F" | sed -n 's/.*exported_ms=\([0-9]*\).*/\1/p')
NOW=$(($(date +%s) * 1000))
STEP=$((14 * 86400000))
SHIFT=$(( (NOW - EXP) / STEP * STEP ))
npx -y wrangler@4 d1 execute mesaviva --local --file "$F" >/dev/null
npx -y wrangler@4 d1 execute mesaviva --local --command "UPDATE sessions SET started_at=started_at+$SHIFT; UPDATE events SET ts=ts+$SHIFT, ts_server=ts_server+$SHIFT; UPDATE orders SET ts=ts+$SHIFT;" >/dev/null
# Rebuild the ledger lines from the loaded orders and mark every day for a rollup recompute
# (the BACKFILL block of the ledger migration; the first dashboard or Vendas read recomputes).
B=$(mktemp)
sed -n '/^-- BEGIN BACKFILL/,/^-- END BACKFILL/p' migrations/0007_ledger.sql > "$B"
npx -y wrangler@4 d1 execute mesaviva --local --file "$B" >/dev/null
# Demo stock counts of Casa Oliva (costing, migration 0011): two counts around last week's sales.
sed -n '/^-- BEGIN DEMO STOCK/,/^-- END DEMO STOCK/p' migrations/0011_costs.sql > "$B"
npx -y wrangler@4 d1 execute mesaviva --local --file "$B" >/dev/null
rm -f "$B"
echo "demo data loaded (shifted $((SHIFT / 86400000)) days)"
