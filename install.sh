#!/bin/sh

set -eu

fail() {
    printf 'formation installer: %s\n' "$*" >&2
    exit 1
}

usage() {
    printf '%s\n' 'Usage: sh install.sh vMAJOR.MINOR.PATCH' \
        'Installs the matching GitHub release binary in $FORMATION_INSTALL_DIR or $HOME/.local/bin.'
}

if [ "$#" -eq 1 ] && [ "$1" = "--help" ]; then
    usage
    exit 0
fi

[ "$#" -eq 1 ] || fail "pass a release tag such as v0.1.0"
version=$1
case "$version" in
    *[!v0-9.]*) fail "invalid release tag: $version" ;;
esac
printf '%s\n' "$version" | grep -Eq '^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$' ||
    fail "invalid release tag: $version"

case "$(uname -m)" in
    arm64 | aarch64) arch=aarch64 ;;
    x86_64 | amd64) arch=x86_64 ;;
    *) fail "unsupported CPU architecture" ;;
esac
case "$(uname -s)" in
    Darwin) target="$arch-apple-darwin" ;;
    Linux) target="$arch-unknown-linux-gnu" ;;
    *) fail "supported systems are macOS and Linux" ;;
esac

if command -v sha256sum >/dev/null 2>&1; then
    checksum() { sha256sum; }
elif command -v shasum >/dev/null 2>&1; then
    checksum() { shasum -a 256; }
else
    fail "sha256sum or shasum is required"
fi

command -v curl >/dev/null 2>&1 || fail "curl is required"
command -v openssl >/dev/null 2>&1 || fail "openssl is required"
install_dir=${FORMATION_INSTALL_DIR:-"${HOME:?HOME is not set}/.local/bin"}
case "$install_dir" in
    /*) ;;
    *) install_dir="$PWD/$install_dir" ;;
esac

scratch=$(mktemp -d "${TMPDIR:-/tmp}/formation-install.XXXXXX")
staged=
cleanup() {
    if [ -n "$staged" ]; then
        rm -f "$staged"
    fi
    rm -rf "$scratch"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

download() {
    curl --disable --fail --silent --show-error --location --retry 3 \
        --proto '=https' --proto-redir '=https' --output "$2" "$1" ||
        fail "could not download $1"
}

asset="formation-$target"
release_url="https://github.com/constellation-works/formation/releases/download/$version"
# Keep this trust anchor in sync with release-signing.pub. It is never downloaded.
cat > "$scratch/release-signing.pub" <<'KEY'
-----BEGIN PUBLIC KEY-----
MIIBojANBgkqhkiG9w0BAQEFAAOCAY8AMIIBigKCAYEAsJLQ0v9H+bxoOkUweHnQ
Ytrc6BwxUKEi2VtURhRPkJE1NV4vB0lFU3E21O9gyzDLIDGh7K3xQxZBzYQuyHAY
ejIQJcUslyw36ijD9EgTGCH1BKh7ChI8EcPaZ+xdzzdeX5M+MmGviSBaX3Lb63jB
+IOP25aH4igo9oejPjPIUomKHjpImJhES9I2iABTs/TFqSJZYhLnoP5wUfQwqKRm
IeyzXX4ddTay8EKR6Op50o6GvkfwsCBy9k8zlZaQKZa5VYj+VvmP4bddwI2qkZ7f
WFv2DGzx0Mkh7HJhc6Oz5wP/KxbOhATbUcsHjhk4XXnWkiP5I0eLSF54I7IXrOWR
LnI8p14fppLsztdiZGewSorVHYXh5KdJiINWHHo/kUsQig7IbRv7Pd8EO6ERxeiD
PzJso+pj8W4mTRiK5U8K2NK9fOfXWDh7I6Q0Ek5C4KeZOhotDflj1pKNC2biZOMb
Z2L0TXKCEmh3LnSMCW52Vp0bF5G22dbdKaad90GMmwylAgMBAAE=
-----END PUBLIC KEY-----
KEY
manifest="$scratch/formation-checksums.txt"
download "$release_url/formation-checksums.txt" "$manifest"
download "$release_url/formation-checksums.txt.sig" "$manifest.sig"
openssl dgst -sha256 -verify "$scratch/release-signing.pub" -signature "$manifest.sig" "$manifest" >/dev/null 2>&1 ||
    fail "invalid release checksum signature for $version"

expected=$(LC_ALL=C awk -v asset="$asset" '
    substr($0, 65) == "  " asset { digest = substr($0, 1, 64); matches++ }
    END { if (matches != 1 || digest !~ /^[0-9a-f]+$/) exit 1; print digest }
' "$manifest") || fail "missing or invalid signed SHA-256 for $asset"

download "$release_url/$asset" "$scratch/formation"
actual=$(checksum < "$scratch/formation")
[ "${actual%% *}" = "$expected" ] || fail "SHA-256 mismatch for $asset"

mkdir -p "$install_dir"
destination="$install_dir/formation"
[ ! -L "$destination" ] && [ ! -d "$destination" ] ||
    fail "refusing to replace $destination"

staged=$(mktemp "$install_dir/.formation.XXXXXX")
install -m 0755 "$scratch/formation" "$staged"
mv -f "$staged" "$destination"
staged=
printf 'Installed Formation %s to %s\n' "$version" "$destination"
