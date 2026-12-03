#!/usr/bin/env bash
# Builds Uberleaf.app and its .dmg.
#
#   APPLE_SIGNING_IDENTITY  "Developer ID Application: Name (TEAMID)" to sign; ad-hoc signed otherwise
#   APPLE_ID, APPLE_PASSWORD, APPLE_TEAM_ID
#   or APPLE_API_ISSUER, APPLE_API_KEY, APPLE_API_KEY_PATH
#                           notarize and staple too (needs a Developer ID identity)
#   UNIVERSAL=1             build for both Apple silicon and Intel Macs
set -euo pipefail

app_dir="$(cd "$(dirname "$0")/.." && pwd)"
cd "$app_dir"

[ -d node_modules ] || npm install

target_dir="$(cargo metadata --manifest-path src-tauri/Cargo.toml --format-version 1 --no-deps |
  node -pe 'JSON.parse(require("fs").readFileSync(0)).target_directory')"
args=(--bundles app,dmg)
bundle_root="$target_dir/release/bundle"
if [ "${UNIVERSAL:-}" = 1 ]; then
  rustup target add aarch64-apple-darwin x86_64-apple-darwin
  args+=(--target universal-apple-darwin)
  bundle_root="$target_dir/universal-apple-darwin/release/bundle"
fi

if [ -z "${APPLE_SIGNING_IDENTITY:-}" ]; then
  echo "No APPLE_SIGNING_IDENTITY: signing ad hoc, so the app runs only on this Mac." >&2
  export APPLE_SIGNING_IDENTITY="-"
fi

npx tauri build "${args[@]}"

app="$bundle_root/macos/Uberleaf.app"
codesign --verify --deep --strict "$app"
if [ "$APPLE_SIGNING_IDENTITY" != "-" ]; then
  spctl --assess --type execute --verbose "$app" || echo "Gatekeeper rejects the app until it is notarized." >&2
fi

echo "$app"
ls "$bundle_root"/dmg/*.dmg
