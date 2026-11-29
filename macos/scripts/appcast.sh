#!/usr/bin/env bash
# Writes dist/appcast.xml, the Sparkle update feed for one release: the Mac zip, signed with the update key.
#   UPDATE_SIGNING_KEY=<Ed25519 private key, PEM> scripts/appcast.sh <zip> <tag>
# The feed is uploaded to the GitHub release; the installed apps read releases/latest/download/appcast.xml
# (SUFeedURL in Info.plist, see build-app.sh) and download the zip from the release named in it.
# The key is the same one that signs update-signatures.json for Windows and Linux (a secret of the
# desktop-release environment; local copy keys/UPDATE_SIGNING_KEY.pem). Sparkle wants it as the base64 of the
# raw 32-byte seed, so it is converted here and passed on stdin: it is never written to disk.
# Refuses to write a feed the app would reject: the key must match SUPublicEDKey of dist/RemoteSSH.app.
set -euo pipefail
cd "$(dirname "$0")/.."

ZIP=${1:?usage: appcast.sh <zip> <tag>}
TAG=${2:?usage: appcast.sh <zip> <tag>}
: "${UPDATE_SIGNING_KEY:?Set UPDATE_SIGNING_KEY to the Ed25519 private key (PEM)}"
REPO=${GITHUB_REPOSITORY:-Fahed-Alhammadi/RemoteSSH}
TOOLS=.build/artifacts/sparkle/Sparkle/bin
[ -x "$TOOLS/generate_appcast" ] || { echo "Sparkle's tools are missing ($TOOLS): run swift build first" >&2; exit 1; }

sparkle_key() {  # private (seed) or public half of the key, in Sparkle's form
  node -e '
    const { createPrivateKey, createPublicKey } = require("node:crypto");
    const key = createPrivateKey(process.env.UPDATE_SIGNING_KEY);
    const der = process.argv[1] === "public"
      ? createPublicKey(key).export({ type: "spki", format: "der" })
      : key.export({ type: "pkcs8", format: "der" });
    console.log(der.subarray(-32).toString("base64"));' "$1"
}

EXPECTED=$(/usr/libexec/PlistBuddy -c 'Print :SUPublicEDKey' dist/RemoteSSH.app/Contents/Info.plist)
[ "$(sparkle_key public)" = "$EXPECTED" ] || { echo "::error::UPDATE_SIGNING_KEY does not match SUPublicEDKey in the app" >&2; exit 1; }

FEED=$(mktemp -d)
trap 'rm -rf "$FEED"' EXIT
cp "$ZIP" "$FEED/"
sparkle_key private | "$TOOLS/generate_appcast" --ed-key-file - \
  --download-url-prefix "https://github.com/$REPO/releases/download/$TAG/" \
  --link "https://fahed-alhammadi.github.io/RemoteSSH/" \
  --full-release-notes-url "https://github.com/$REPO/releases/tag/$TAG" \
  -o dist/appcast.xml "$FEED"

# The download must carry a signature that the public key in the app accepts.
SIGNATURE=$(sed -n 's/.*sparkle:edSignature="\([^"]*\)".*/\1/p' dist/appcast.xml | head -1)
[ -n "$SIGNATURE" ] || { echo "::error::appcast.xml has no signature" >&2; exit 1; }
sparkle_key private | "$TOOLS/sign_update" --ed-key-file - --verify "$ZIP" "$SIGNATURE"
echo "Wrote dist/appcast.xml for $TAG"
