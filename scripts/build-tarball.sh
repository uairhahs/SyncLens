#!/usr/bin/env bash
# Build the per-user release tarball: synclens-<version>-linux-x86_64.tar.gz
#
#   scripts/build-tarball.sh [SOURCE_DIR] [OUT_DIR]
#
# SOURCE_DIR defaults to this repository and OUT_DIR to ./dist. The tarball
# holds a relocatable tree for scripts/install.sh --user:
#
#   bin/synclens, bin/synclensctl
#   share/applications/synclens.desktop, synclens-placeholder.desktop
#   share/mime/packages/synclens.xml
#   share/kio/servicemenus/synclens.desktop, share/nemo/actions/*.nemo_action
#   share/icons/hicolor/scalable/{apps,status}/synclens*.svg
#   share/systemd/user/synclens.service   ($XDG_DATA_HOME/systemd/user)
#   share/licenses/synclens/LICENSE
#   VERSION
#
# The binary links against the system Qt, so build it against the oldest Qt
# the tarball should run on (CI uses Debian 13, Qt 6.8).
set -euo pipefail

here="$(cd "$(dirname "$0")/.." && pwd)"
src="$(cd "${1:-${here}}" && pwd)"
out="${2:-${PWD}/dist}"
mkdir -p "${out}"
out="$(cd "${out}" && pwd)"

version="$(sed -n 's/^version = "\(.*\)"$/\1/p' "${src}/Cargo.toml")" || true
[[ -n ${version} ]] || {
	echo "error: no version in ${src}/Cargo.toml" >&2
	exit 1
}
machine="$(uname -m)"
name="synclens-${version}-linux-${machine}"

work="$(mktemp -d)"
trap 'rm -rf "${work}"' EXIT
stage="${work}/${name}"

# Access Qt's data symbols through the GOT instead of copying them into the
# executable. Arch and its derivatives build Qt with no_direct_extern_access,
# and the loader refuses (exit 127) an executable with copy relocations against
# such a Qt. Debian's Qt does not ask for this flag, so add it here for the
# tarball to run on both.
export CXXFLAGS="${CXXFLAGS-} -mno-direct-extern-access"
export QMAKE="${QMAKE:-$(command -v qmake6)}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-${work}/build}"
cargo build --release --locked --manifest-path "${src}/Cargo.toml"
"${src}/scripts/install-files.sh" / "${stage}" >/dev/null
strip "${stage}/bin/synclens" "${stage}/bin/synclensctl"

# systemd looks for per-user units in $XDG_DATA_HOME/systemd/user, not lib/.
mkdir -p "${stage}/share/systemd/user"
mv "${stage}/lib/systemd/user/synclens.service" "${stage}/share/systemd/user/"
rm -rf "${stage:?}/lib"

echo "${version}" >"${stage}/VERSION"

tar -C "${work}" -czf "${out}/${name}.tar.gz" "${name}"
(cd "${out}" && sha256sum "${name}.tar.gz" >"${name}.tar.gz.sha256")
echo "${out}/${name}.tar.gz"
