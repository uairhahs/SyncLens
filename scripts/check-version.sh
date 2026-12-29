#!/usr/bin/env bash
# Check that every file carrying the release version agrees with Cargo.toml.
#
#   scripts/check-version.sh           compare the files with each other
#   scripts/check-version.sh v0.2.5    also require them to match this tag
set -euo pipefail
cd "$(dirname "$0")/.."

version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml)"
[[ -n $version ]] || {
	echo "error: no version in Cargo.toml" >&2
	exit 1
}

fail=0
check() { # file, value found, what it is
	if [[ $2 != "$version" ]]; then
		echo "mismatch: $1 has $3 '${2:-<none>}', Cargo.toml has '$version'" >&2
		fail=1
	else
		echo "ok: $1 ($3 $2)"
	fi
}

pkgver="$(sed -n 's/^pkgver=//p' packaging/PKGBUILD)"
check packaging/PKGBUILD "${pkgver}" pkgver
refs="$(grep -o 'SyncLens/v[0-9.]*[0-9]' README.md || true)"
while read -r ref; do
	[[ -n ${ref} ]] || continue
	check README.md "${ref#SyncLens/v}" "tag reference"
done <<<"${refs}"

if [[ $# -gt 0 ]]; then
	check "git tag" "${1#v}" tag
fi

exit "$fail"
