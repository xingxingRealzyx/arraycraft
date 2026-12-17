#!/bin/bash
# Exercise the signed host and bundled solver in a private copy, without writing a user project.
set -euo pipefail
cd "$(dirname "$0")/.."
export MACOSX_DEPLOYMENT_TARGET=13.0 COPYFILE_DISABLE=1
if [[ "${ARRAYCRAFT_SKIP_BUILD:-0}" != 1 ]]; then app/build.sh; fi
root="$(mktemp -d)"
trap 'rm -rf "$root"' EXIT
cp -R dist/ArrayCraft.app "$root/"
bundle="$root/ArrayCraft.app"
version="$(plutil -extract CFBundleShortVersionString raw "$bundle/Contents/Info.plist")"
[[ "$("$bundle/Contents/Helpers/arraycraft" --version)" == "ArrayCraft $version" ]]
app/compile-swift.sh -swift-version 5 -warnings-as-errors -D WORKBENCH_TEST app/main.swift app/Solver.swift tests/Workbench.swift -o "$bundle/Contents/MacOS/ArrayCraft"
codesign -f -s - "$bundle"
"$bundle/Contents/MacOS/ArrayCraft"
