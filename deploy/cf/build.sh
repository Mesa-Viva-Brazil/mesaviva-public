#!/bin/sh
# Build the Rust Worker (wasm) and the static assets folder for wrangler.
set -e
cd "$(dirname "$0")/../.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$(pwd)/worker/target}"
(cd worker && worker-build --release)
# Static assets are served by Cloudflare at /static/... without running the Worker.
rm -rf public && mkdir -p public
cp -R static public/static
rm -rf public/static/tools
cp deploy/cf/_headers public/_headers
