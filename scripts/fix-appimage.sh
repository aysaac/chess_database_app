#!/usr/bin/env bash
# Takes the bundled libwayland out of an AppImage, in place.
#
# Tauri's packager copies the build system's libwayland into the AppImage. The
# graphics drivers always come from the system it runs on, and newer ones don't
# work with that old copy: the app stops at once with "Could not create
# surfaceless EGL display: EGL_BAD_ALLOC" (seen on Arch with v1.0.0). Without
# it, the app uses the system's libwayland, which the drivers there need anyway.
#
# Usage: scripts/fix-appimage.sh FILE.AppImage   (needs squashfs-tools)
set -euo pipefail

app="$(realpath "$1")"
work="$(mktemp -d "$(dirname "$app")/fix-appimage.XXXXXX")"
trap 'rm -rf "$work"' EXIT
cd "$work"

chmod +x "$app"
# An AppImage is a small program (the runtime) followed by a squashfs image.
offset="$("$app" --appimage-offset)"
comp="$(unsquashfs -s -o "$offset" "$app" | awk '$1 == "Compression" { print $2 }')"
unsquashfs -q -n -o "$offset" -d root "$app" >/dev/null

shopt -s nullglob
libs=(root/usr/lib/libwayland-*)
if ((${#libs[@]} == 0)); then
  echo "fix-appimage: no libwayland in $(basename "$app"), nothing to do"
  exit 0
fi
printf 'fix-appimage: removing %s\n' "${libs[@]##*/}"
rm "${libs[@]}"

mksquashfs root image -comp "$comp" -root-owned -noappend -no-progress -quiet >/dev/null
{ head -c "$offset" "$app"; cat image; } >new
chmod +x new
mv new "$app"
