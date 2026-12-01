#!/bin/sh
# Deploy Mesa Viva to Cloudflare (Workers Paid, US$5/month): apply DB migrations, build, upload.
#   sh deploy/cf/deploy.sh
#   MV_WRANGLER_CONFIG=wrangler.v2.toml sh deploy/cf/deploy.sh   a second copy (own Worker + D1)
set -e
cd "$(dirname "$0")/../.."
CFG="${MV_WRANGLER_CONFIG:-wrangler.toml}"
DB=$(sed -n 's/^database_name *= *"\([^"]*\)".*/\1/p' "$CFG" | head -1)
[ -n "$DB" ] || { echo "no database_name in $CFG" >&2; exit 1; }
# Table QR links and diner sessions are signed with this secret; without it orders, waiter
# calls and analytics are refused. Set it once: npx wrangler secret put MV_TABLE_KEY
if ! npx -y wrangler@4 secret list --config "$CFG" 2>/dev/null | grep -q '"MV_TABLE_KEY"'; then
  echo "MV_TABLE_KEY is not set. Run: openssl rand -base64 32 | npx wrangler secret put MV_TABLE_KEY --config $CFG" >&2
  exit 1
fi
npx -y wrangler@4 d1 migrations apply "$DB" --remote --config "$CFG"
npx -y wrangler@4 deploy --config "$CFG"
curl -fs -o /dev/null -w "public HTTPS: %{http_code} ${MV_URL:-https://SEU-DOMINIO}/healthz\n" ${MV_URL:-https://SEU-DOMINIO}/healthz || echo "public HTTPS: not answering yet (DNS can take a minute)"
