#!/bin/sh
# Install the release build for the current account only, with no admin
# rights: the program, its launcher, its icons and the .topdrawer file
# type, all under ~/.local. It unpacks the same package a real install
# uses, so what is tested is what is shipped.
#
#   cd app && npm run tauri build -- --bundles rpm
#   ../scripts/install-linux-user.sh            # install
#   ../scripts/install-linux-user.sh --remove   # take it off again
#
# Removing leaves the app's data (~/.local/share/uk.co.tinpot.topdrawer) alone.
set -eu
share="$HOME/.local/share"
if [ "${1:-}" = "--remove" ]; then
  rm -f "$HOME/.local/bin/topdrawer-app" "$share/applications/topdrawer.desktop" \
        "$share/mime/packages/topdrawer.xml" "$share"/icons/hicolor/*/apps/topdrawer-app.png
  update-mime-database "$share/mime"
  update-desktop-database "$share/applications"
  echo "Top Drawer removed for this account. Its data was left in place."
  exit 0
fi
here=$(cd "$(dirname "$0")/.." && pwd)
rpm=$(ls -t "$here"/app/src-tauri/target/release/bundle/rpm/*.rpm 2>/dev/null | head -1)
[ -n "$rpm" ] || { echo "No package found. Build one first: cd app && npm run tauri build -- --bundles rpm" >&2; exit 1; }
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
(cd "$tmp" && rpm2cpio "$rpm" | cpio -idm --quiet)
mkdir -p "$HOME/.local/bin" "$share/applications" "$share/mime/packages"
install -m 755 "$tmp/usr/bin/topdrawer-app" "$HOME/.local/bin/topdrawer-app"
cp "$tmp/usr/share/mime/packages/topdrawer.xml" "$share/mime/packages/"
for size in 32x32 128x128; do
  mkdir -p "$share/icons/hicolor/$size/apps"
  cp "$tmp/usr/share/icons/hicolor/$size/apps/topdrawer-app.png" "$share/icons/hicolor/$size/apps/"
done
mkdir -p "$share/icons/hicolor/256x256/apps"
cp "$tmp/usr/share/icons/hicolor/256x256@2/apps/topdrawer-app.png" "$share/icons/hicolor/256x256/apps/"
sed "s|^Exec=topdrawer-app|Exec=$HOME/.local/bin/topdrawer-app|" "$tmp/usr/share/applications/Top Drawer.desktop" > "$share/applications/topdrawer.desktop"
update-mime-database "$share/mime"
update-desktop-database "$share/applications"
gtk-update-icon-cache -q -t "$share/icons/hicolor" 2>/dev/null || true
xdg-mime default topdrawer.desktop application/x-topdrawer
echo "Top Drawer installed for this account. Files ending .topdrawer open with it."
