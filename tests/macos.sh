#!/bin/bash
# Exercise the signed host and bundled solver in a private copy, without writing a user project.
set -euo pipefail
cd "$(dirname "$0")/.."
export MACOSX_DEPLOYMENT_TARGET=13.0 COPYFILE_DISABLE=1
if [[ "${ARRAYCRAFT_SKIP_BUILD:-0}" != 1 ]]; then app/build.sh; fi
root="$(mktemp -d)"
export CRAFT_TEST_DOMAIN="com.xingxingrealzyx.arraycraft.tests.$(uuidgen)"
trap 'defaults delete "$CRAFT_TEST_DOMAIN" >/dev/null 2>&1 || true; rm -rf "$root"' EXIT
cp -R dist/ArrayCraft.app "$root/"
bundle="$root/ArrayCraft.app"
version="$(plutil -extract CFBundleShortVersionString raw "$bundle/Contents/Info.plist")"
[[ "$("$bundle/Contents/Helpers/arraycraft" --version)" == "ArrayCraft $version" ]]
app/compile-swift.sh -swift-version 5 -warnings-as-errors -D WORKBENCH_TEST app/main.swift app/Solver.swift app/Appearance.swift tests/Workbench.swift -o "$bundle/Contents/MacOS/ArrayCraft"
# An offline stand-in records exactly what the app menu sent to the updater.
export CRAFT_TEST_UPDATER="$root/updater-request"
helper="$bundle/Contents/MacOS/craft-updater-gui"
[[ ! -e "$helper" && ! -L "$helper" ]]
cat >"$helper" <<'SH'
#!/bin/sh
set -eu
printf '%s %s %s\n' "$*" "$CRAFT_UI_THEME" "$CRAFT_UI_LANGUAGE" >"$CRAFT_TEST_UPDATER"
SH
chmod 700 "$helper"
codesign -f -s - "$helper"
codesign -f -s - "$bundle"
CRAFT_APPEARANCE_SEED=1 "$bundle/Contents/MacOS/ArrayCraft"
CRAFT_APPEARANCE_SEED=0 "$bundle/Contents/MacOS/ArrayCraft"
