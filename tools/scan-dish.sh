#!/bin/sh
# Photos of a dish -> menu-ready 3D files, all on this Mac (Apple Object Capture + Blender).
#   tools/scan-dish.sh <photos-folder> <dish-name> <width-cm>
# Writes static/models/<name>.glb (web + Android AR), static/models/<name>.usdz (iPhone AR),
# static/spins/<name>.webp (phones without 3D) and static/posters/<name>.webp (menu photo).
set -e
cd "$(dirname "$0")/.."
PHOTOS="$1"; NAME="$2"; WIDTH="$3"
[ -d "$PHOTOS" ] && [ -n "$NAME" ] && [ -n "$WIDTH" ] || { echo "usage: tools/scan-dish.sh <photos-folder> <dish-name> <width-cm>"; exit 2; }
BLENDER=/Applications/Blender.app/Contents/MacOS/Blender
WORK="assets-build/scan-$NAME"; mkdir -p "$WORK" static/models static/spins static/posters
echo "1/4 Object Capture ($(ls "$PHOTOS" | wc -l | tr -d ' ') photos)"
./bin/mesaviva-capture "$PHOTOS" "$WORK/capture.usdz" reduced | grep -E "done|error|skipped" || true
echo "2/4 true size ($WIDTH cm) and web model"
"$BLENDER" -b -P tools/blender/capture_to_glb.py -- "$WORK/capture.usdz" "$WIDTH" "$WORK/$NAME.glb" "$WORK/check.png" 2>&1 | grep -E "SIZE_CM|Traceback" || true
npx -y @gltf-transform/cli@4 optimize "$WORK/$NAME.glb" "static/models/$NAME.glb" --compress draco --texture-compress webp --texture-size 1024 >/dev/null
echo "3/4 iPhone USDZ and turntable"
LIGHT=0 "$BLENDER" -b -P tools/blender/usdz_and_spin.py -- "$WORK/$NAME.glb" "$NAME" "$WORK" 2>&1 | grep -E "Traceback" || true
(cd "$WORK/usdz/$NAME-src" && usdzip --arkitAsset "$NAME.usdc" "$OLDPWD/static/models/$NAME.usdz" >/dev/null)
usdchecker --arkit "static/models/$NAME.usdz" | tail -1
img2webp -loop 0 -lossy -q 70 -d 83 "$WORK/spin-frames/$NAME"/*.png -o "static/spins/$NAME.webp" >/dev/null
echo "4/4 menu photo"
cwebp -quiet -q 82 -resize 480 480 "$WORK/spin-frames/$NAME/03.png" -o "static/posters/$NAME.webp"
ls -la "static/models/$NAME.glb" "static/models/$NAME.usdz" "static/spins/$NAME.webp" "static/posters/$NAME.webp"
echo "Done. Set the dish's model to '$NAME' and size to $WIDTH cm."
