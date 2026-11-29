#!/bin/sh

# Exercise the installer against the native artifact without network access.
set -eu

artifact=$1
version=$2
asset=${artifact##*/}
case "$artifact" in
    /*) ;;
    *) artifact="$PWD/$artifact" ;;
esac

fixture=$(mktemp -d "${TMPDIR:-/tmp}/formation-test-install.XXXXXX")
trap 'rm -rf "$fixture"' EXIT
mkdir "$fixture/bin" "$fixture/assets"
cp "$artifact" "$artifact.sha256" "$fixture/assets/"

cat > "$fixture/bin/curl" <<'FETCH'
#!/bin/sh
set -eu
while [ "$1" != "--output" ]; do shift; done
output=$2
url=$3
case "$url" in
    https://github.com/constellation-works/formation/releases/download/"$EXPECTED_TAG"/"$EXPECTED_ASSET" | \
    https://github.com/constellation-works/formation/releases/download/"$EXPECTED_TAG"/"$EXPECTED_ASSET".sha256)
        cp "$FIXTURE_ASSETS/${url##*/}" "$output"
        ;;
    *)
        printf 'Unexpected installer URL: %s\n' "$url" >&2
        exit 1
        ;;
esac
FETCH
chmod +x "$fixture/bin/curl"

export PATH="$fixture/bin:$PATH"
export EXPECTED_TAG="$version" EXPECTED_ASSET="$asset" FIXTURE_ASSETS="$fixture/assets"
export FORMATION_INSTALL_DIR="$fixture/install"

sh install.sh "$version"
installed="$FORMATION_INSTALL_DIR/formation"
test "$("$installed" --version)" = "formation ${version#v}"
cmp "$artifact" "$installed"

# A bad download must fail before replacing the previously installed binary.
printf 'damaged\n' >> "$fixture/assets/$asset"
if sh install.sh "$version" > "$fixture/error" 2>&1; then
    printf 'Installer accepted an invalid checksum\n' >&2
    exit 1
fi
grep -F 'SHA-256 mismatch' "$fixture/error"
cmp "$artifact" "$installed"
