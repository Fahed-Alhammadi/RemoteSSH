#!/usr/bin/env bash
# Retakes screenshots/linux/ from a released RemoteSSH (the .deb of GitHub Releases) with sample data only.
# Runs in one throwaway container on the Linux test VM (DOCKER_HOST=ssh://claude-vm): demo SSH and FTPS servers,
# a virtual display, WebKitWebDriver. Usage: scripts/linux-screenshots.sh 3.0.1
# Then make the README pictures: node scripts/readme-pictures.mjs (see its header).
set -euo pipefail
VERSION=${1:?usage: scripts/linux-screenshots.sh X.Y.Z}
ROOT=$(cd "$(dirname "$0")/.." && pwd)
export DOCKER_HOST=${DOCKER_HOST:-ssh://claude-vm}
NAME=remotessh-shots
OLD=$(docker images -q "$NAME:latest" 2>/dev/null || true)
docker build -q -t "$NAME:latest" --build-arg VERSION="$VERSION" -f "$ROOT/desktop/e2e/linux/Dockerfile" "$ROOT/desktop" >/dev/null
NEW=$(docker images -q "$NAME:latest")
[ -n "$OLD" ] && [ "$OLD" != "$NEW" ] && docker rmi "$OLD" >/dev/null 2>&1 || true
docker rm -fv "$NAME" >/dev/null 2>&1 || true
docker run --name "$NAME" --hostname demo --add-host demo:127.0.0.1 --add-host files.demo:127.0.0.1 --shm-size 512m "$NAME:latest"
OUT=$(mktemp -d)
docker cp "$NAME:/out/." "$OUT/"
docker rm -fv "$NAME" >/dev/null
ls "$OUT"
for f in "$OUT"/*-light.png "$OUT"/*-dark.png; do
  [ -e "$f" ] && cp "$f" "$ROOT/screenshots/linux/"
done
rm -rf "$OUT"
echo "screenshots/linux updated from RemoteSSH $VERSION"
