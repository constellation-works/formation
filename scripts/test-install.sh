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
cp "$artifact" "$fixture/assets/"
openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 -out "$fixture/key.pem" 2>/dev/null
openssl pkey -in "$fixture/key.pem" -pubout -out "$fixture/key.pub"

# Only the test copy trusts the fixture key. The same OpenSSL verification runs.
awk -v key="$fixture/key.pub" '
    /^-----BEGIN PUBLIC KEY-----$/ { while ((getline line < key) > 0) print line; skipping = 1 }
    /^-----END PUBLIC KEY-----$/ { skipping = 0; next }
    !skipping
' install.sh > "$fixture/install.sh"
manifest="$fixture/assets/formation-checksums.txt"
printf '# release %s\n%s  %s\n' "$version" "$(cat "$artifact.sha256")" "$asset" > "$manifest"
openssl dgst -sha256 -sign "$fixture/key.pem" -out "$manifest.sig" "$manifest"

cat > "$fixture/bin/curl" <<'FETCH'
#!/bin/sh
set -eu
while [ "$1" != "--output" ]; do shift; done
output=$2
url=$3
case "$url" in
    https://github.com/constellation-works/formation/releases/download/"$EXPECTED_TAG"/"$EXPECTED_ASSET" | \
    https://github.com/constellation-works/formation/releases/download/"$EXPECTED_TAG"/formation-checksums.txt | \
    https://github.com/constellation-works/formation/releases/download/"$EXPECTED_TAG"/formation-checksums.txt.sig)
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

no_path_guidance() {
    if grep -F 'export PATH=' "$1"; then
        printf 'Unexpected PATH guidance in %s\n' "$1" >&2
        exit 1
    fi
}

if sh install.sh "$version" > "$fixture/error" 2>&1; then
    printf 'Installer trusted a different signing key\n' >&2
    exit 1
fi
grep -F 'invalid release checksum signature' "$fixture/error"
no_path_guidance "$fixture/error"
test ! -e "$FORMATION_INSTALL_DIR/formation"

sh "$fixture/install.sh" "$version" > "$fixture/output"
grep -F 'export PATH=' "$fixture/output"
installed="$FORMATION_INSTALL_DIR/formation"
test "$("$installed" --version)" = "formation ${version#v}"
cmp "$artifact" "$installed"

# A child shell represents a client hook.
for install_case in default custom; do
    case "$install_case" in
        default)
            HOME="$fixture/home"
            export HOME
            unset FORMATION_INSTALL_DIR
            expected_dir="$HOME/.local/bin"
            ;;
        custom)
            FORMATION_INSTALL_DIR="$fixture/custom dir +@_-.bin"
            export FORMATION_INSTALL_DIR
            expected_dir=$FORMATION_INSTALL_DIR
            ;;
    esac
    sh "$fixture/install.sh" "$version" > "$fixture/output"
    grep -F 'future terminals and clients' "$fixture/output"
    path_command=$(sed -n '/^  export PATH=/s/^  //p' "$fixture/output")
    test -n "$path_command"
    (
        eval "$path_command"
        test "$(formation --version)" = "formation ${version#v}"
        test "$(sh -c 'command -v formation')" = "$expected_dir/formation"
    )
done

# An empty or unset PATH must leave just the installed directory.
(
    PATH=
    eval "$path_command"
    test "$PATH" = "$expected_dir"
    unset PATH
    eval "$path_command"
    test "$PATH" = "$expected_dir"
)

# Keep unusual names out of commands and control characters off the terminal.
for suffix in "dir:bin" "dir's bin" "$(printf 'two\nlines')"; do
    FORMATION_INSTALL_DIR="$fixture/$suffix" sh "$fixture/install.sh" "$version" > "$fixture/output"
    no_path_guidance "$fixture/output"
    grep -F 'use the full path' "$fixture/output"
    test "$(wc -l < "$fixture/output")" -eq 1
done

# No correction is needed when PATH already resolves the new executable.
PATH="$FORMATION_INSTALL_DIR:$PATH" sh "$fixture/install.sh" "$version" > "$fixture/output"
no_path_guidance "$fixture/output"

# An older executable earlier on PATH must not hide the new installation.
printf '#!/bin/sh\nexit 0\n' > "$fixture/bin/formation"
chmod +x "$fixture/bin/formation"
(
    export PATH="$fixture/bin:$FORMATION_INSTALL_DIR:$PATH"
    sh "$fixture/install.sh" "$version" > "$fixture/output"
    grep -Fx "  $path_command" "$fixture/output"
    eval "$path_command"
    test "$(command -v formation)" = "$FORMATION_INSTALL_DIR/formation"
)

FORMATION_INSTALL_DIR="$fixture/install"
export FORMATION_INSTALL_DIR
cp "$manifest" "$fixture/valid"
for header in '' '# release v99.88.77'; do
    { if [ -n "$header" ]; then echo "$header"; fi; tail -n +2 "$fixture/valid"; } > "$manifest"
    openssl dgst -sha256 -sign "$fixture/key.pem" -out "$manifest.sig" "$manifest"
    if sh "$fixture/install.sh" "$version" > "$fixture/error" 2>&1; then exit 1; fi
    grep -F 'missing or invalid signed' "$fixture/error"
    no_path_guidance "$fixture/error"
    cmp "$artifact" "$installed"
done
cp "$fixture/valid" "$manifest"
openssl dgst -sha256 -sign "$fixture/key.pem" -out "$manifest.sig" "$manifest"

# A bad download must fail before replacing the previously installed binary.
printf 'damaged\n' >> "$fixture/assets/$asset"
if sh "$fixture/install.sh" "$version" > "$fixture/error" 2>&1; then
    printf 'Installer accepted an invalid checksum\n' >&2
    exit 1
fi
grep -F 'SHA-256 mismatch' "$fixture/error"
no_path_guidance "$fixture/error"
cmp "$artifact" "$installed"

# Invalid or absent signatures cannot authorize even the original binary.
cp "$artifact" "$fixture/assets/$asset"
printf '\n' >> "$manifest"
if sh "$fixture/install.sh" "$version" > "$fixture/error" 2>&1; then
    printf 'Installer accepted an invalid signature\n' >&2
    exit 1
fi
grep -F 'invalid release checksum signature' "$fixture/error"
no_path_guidance "$fixture/error"
cmp "$artifact" "$installed"

mv "$manifest.sig" "$fixture/unused.sig"
if sh "$fixture/install.sh" "$version" > "$fixture/error" 2>&1; then
    printf 'Installer accepted a missing signature\n' >&2
    exit 1
fi
grep -F 'could not download' "$fixture/error"
no_path_guidance "$fixture/error"
cmp "$artifact" "$installed"
