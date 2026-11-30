#!/bin/sh
# Deploy Mesa Viva to Cloudflare (Workers Paid, US$5/month): apply DB migrations, build, upload.
#   sh deploy/cf/deploy.sh
set -e
cd "$(dirname "$0")/../.."
# Table QR links and diner sessions are signed with this secret; without it orders, waiter
# calls and analytics are refused. Set it once: npx wrangler secret put MV_TABLE_KEY
if ! npx -y wrangler@4 secret list 2>/dev/null | grep -q '"MV_TABLE_KEY"'; then
  echo "MV_TABLE_KEY is not set. Run: openssl rand -base64 32 | npx wrangler secret put MV_TABLE_KEY" >&2
  exit 1
fi
npx -y wrangler@4 d1 migrations apply mesaviva --remote
npx -y wrangler@4 deploy
curl -fs -o /dev/null -w "public HTTPS: %{http_code} ${MV_URL:-https://SEU-DOMINIO}/healthz\n" ${MV_URL:-https://SEU-DOMINIO}/healthz || echo "public HTTPS: not answering yet (DNS can take a minute)"
