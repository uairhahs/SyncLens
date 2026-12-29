#!/usr/bin/env bash
# Install a finished `cargo build --release`: both programs, the desktop
# entry, icons, file manager actions, the .rsls file type and the user service.
# Every package is made with this script.
#
#   scripts/install-files.sh [PREFIX] [DESTDIR]
#
# PREFIX defaults to /usr/local. DESTDIR is put before it when a package is
# being built. The programs come from $BIN_DIR, by default target/release; set
# it to "" to leave them out. Prints each file it installs.
set -euo pipefail

cd "$(dirname "$0")/.."
prefix="${1:-/usr/local}"
root="${2-}${prefix}"
bin_dir="${BIN_DIR-${CARGO_TARGET_DIR:-target}/release}"

put() { # mode, file, destination below the prefix
	install -Dm"$1" "$2" "${root}/$3"
	echo "${root}/$3"
}

if [[ -n ${bin_dir} ]]; then
	put 755 "${bin_dir}/synclens" bin/synclens
	put 755 "${bin_dir}/synclensctl" bin/synclensctl
fi

put 644 resources/synclens.desktop share/applications/synclens.desktop
put 644 resources/icons/synclens.svg share/icons/hicolor/scalable/apps/synclens.svg
# Tray icons use KDE's current-color-scheme stylesheet so the panel recolours them.
for icon in resources/icons/synclens-tray-*.svg; do
	put 644 "${icon}" "share/icons/hicolor/scalable/status/${icon##*/}"
done

# File manager actions: share, show and add a folder from Dolphin and Nemo.
put 644 resources/fm/synclens-servicemenu.desktop share/kio/servicemenus/synclens.desktop
for action in resources/fm/*.nemo_action; do
	put 644 "${action}" "share/nemo/actions/${action##*/}"
done
# Double-clicking a .rsls placeholder syncs the item to this device.
put 644 resources/fm/synclens-mime.xml share/mime/packages/synclens.xml
put 644 resources/fm/synclens-placeholder.desktop share/applications/synclens-placeholder.desktop

# Opt in with: systemctl --user enable synclens.service
service="$(mktemp)"
trap 'rm -f "${service}"' EXIT
sed "s#@SYNCLENS_BINDIR@#${prefix}/bin#" resources/synclens.service.in >"${service}"
put 644 "${service}" lib/systemd/user/synclens.service

put 644 LICENSE share/licenses/synclens/LICENSE
