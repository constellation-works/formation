#!/bin/sh

# Verify candidate release assets and publish a complete GitHub Release for a tag.
# Enforces STD-16 R4-R7: verifies all 9 required assets and SHA-256 digests before
# visibility, extracts curated CHANGELOG.md notes, publishes automatically with no
# manual draft step, and refuses to overwrite an existing public release on retry.
set -eu

if [ "$#" -lt 2 ] || [ "$#" -gt 5 ]; then
	printf 'usage: %s <tag> <dist-dir> [changelog] [installer] [repo]\n' "$0" >&2
	exit 2
fi

tag=$1
dist_dir=$2
changelog=${3:-CHANGELOG.md}
installer=${4:-install.sh}
repo=${5:-${GITHUB_REPOSITORY:-}}

if [ -z "$repo" ]; then
	printf 'error: repository must be passed or set in GITHUB_REPOSITORY\n' >&2
	exit 1
fi

# Validate plain release tag (vMAJOR.MINOR.PATCH with optional prerelease suffix).
if ! printf '%s\n' "$tag" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?$'; then
	printf 'error: invalid release tag %s\n' "$tag" >&2
	exit 1
fi

version=${tag#v}
prerelease=false
case "$version" in
	*-*) prerelease=true ;;
esac

if command -v sha256sum >/dev/null 2>&1; then
	sha256_file() { sha256sum < "$1" | awk '{print $1}'; }
elif command -v shasum >/dev/null 2>&1; then
	sha256_file() { shasum -a 256 < "$1" | awk '{print $1}'; }
else
	printf 'error: neither sha256sum nor shasum is available\n' >&2
	exit 1
fi

if ! command -v python3 >/dev/null 2>&1; then
	printf 'error: python3 is required to parse release metadata and notes\n' >&2
	exit 1
fi

scratch=$(mktemp -d "${TMPDIR:-/tmp}/formation-publish-release.XXXXXX")
trap 'rm -rf "$scratch"' EXIT

notes_file="$scratch/release-notes.md"
python3 -I - "$changelog" "$version" "$notes_file" <<'PY'
import re
import sys

changelog_path, version, out_path = sys.argv[1], sys.argv[2], sys.argv[3]
try:
    text = open(changelog_path, encoding="utf-8").read()
except OSError as exc:
    sys.exit(f"error: cannot read changelog {changelog_path}: {exc}")

pattern = re.compile(rf"^##[ \t]+{re.escape(version)}(?:[ \t].*)?$")
lines = text.splitlines()
start = next((i for i, line in enumerate(lines) if pattern.match(line)), None)
if start is None:
    sys.exit(f"error: changelog {changelog_path} has no section for version {version}")

body = []
for line in lines[start + 1:]:
    if re.match(r"^##[ \t]+", line):
        break
    body.append(line)

content = "\n".join(body).strip()
if not content:
    sys.exit(f"error: changelog section for version {version} is empty")

with open(out_path, "w", encoding="utf-8") as fh:
    fh.write(content + "\n")
PY

if [ ! -f "$installer" ]; then
	printf 'error: missing required installer asset: %s\n' "$installer" >&2
	exit 1
fi

targets="aarch64-apple-darwin x86_64-apple-darwin aarch64-unknown-linux-gnu x86_64-unknown-linux-gnu"
expected_names_file="$scratch/expected-assets.txt"
: > "$expected_names_file"
printf '%s\n' "$(basename "$installer")" >> "$expected_names_file"

# Verify every target binary and checksum sidecar before any GitHub API call (STD-16 R4/R5).
for target in $targets; do
	binary="$dist_dir/formation-$target"
	sidecar="$binary.sha256"
	if [ ! -f "$binary" ]; then
		printf 'error: missing required binary asset: %s\n' "$binary" >&2
		exit 1
	fi
	if [ ! -f "$sidecar" ]; then
		printf 'error: missing required checksum asset: %s\n' "$sidecar" >&2
		exit 1
	fi
	expected_digest=$(tr -d ' \t\r\n' < "$sidecar")
	if ! printf '%s\n' "$expected_digest" | grep -Eq '^[0-9a-fA-F]{64}$'; then
		printf 'error: invalid SHA-256 sidecar %s\n' "$sidecar" >&2
		exit 1
	fi
	actual_digest=$(sha256_file "$binary")
	if [ "$actual_digest" != "$expected_digest" ]; then
		printf 'error: SHA-256 mismatch for %s (actual %s != sidecar %s)\n' "$binary" "$actual_digest" "$expected_digest" >&2
		exit 1
	fi
	printf '%s\n%s\n' "formation-$target" "formation-$target.sha256" >> "$expected_names_file"
done

LC_ALL=C sort "$expected_names_file" > "$scratch/expected-assets.sorted"

verify_asset_set() {
	json_file=$1
	python3 -I - "$json_file" "$scratch/expected-assets.sorted" <<'PY'
import json
import sys

data = json.load(open(sys.argv[1], encoding="utf-8"))
expected = [line.strip() for line in open(sys.argv[2], encoding="utf-8") if line.strip()]
actual = sorted(a["name"] for a in data.get("assets", []))
if actual != expected:
    missing = sorted(set(expected) - set(actual))
    extra = sorted(set(actual) - set(expected))
    sys.exit(f"asset set mismatch (missing={missing}, extra={extra})")
PY
}

# Check whether a release already exists for this tag (STD-16 R7).
view_json="$scratch/release-view.json"
view_err="$scratch/release-view.err"
if gh release view "$tag" --repo "$repo" --json isDraft,assets > "$view_json" 2> "$view_err"; then
	is_draft=$(python3 -I -c 'import json, sys; print("true" if json.load(open(sys.argv[1]))["isDraft"] else "false")' "$view_json")
	if [ "$is_draft" = "true" ]; then
		printf 'error: draft release already exists for %s; inspect or delete the draft before retrying\n' "$tag" >&2
		exit 1
	fi

	# Existing public release: never write; verify identical assets and exit 0, else refuse (STD-16 R7).
	if ! verify_asset_set "$view_json"; then
		printf 'error: public release %s already exists with a different asset set; refusing to overwrite (fix forward in a new patch release)\n' "$tag" >&2
		exit 1
	fi

	dl_dir="$scratch/published"
	mkdir "$dl_dir"
	gh release download "$tag" --repo "$repo" --dir "$dl_dir"

	installer_name=$(basename "$installer")
	if ! cmp -s "$installer" "$dl_dir/$installer_name"; then
		printf 'error: published %s on %s differs from candidate; refusing to overwrite public release\n' "$installer_name" "$tag" >&2
		exit 1
	fi

	for target in $targets; do
		binary_name="formation-$target"
		sidecar_name="$binary_name.sha256"
		pub_digest=$(sha256_file "$dl_dir/$binary_name")
		pub_sidecar=$(tr -d ' \t\r\n' < "$dl_dir/$sidecar_name")
		if [ "$pub_digest" != "$pub_sidecar" ]; then
			printf 'error: published %s on %s fails its own checksum; refusing to overwrite public release\n' "$binary_name" "$tag" >&2
			exit 1
		fi
		if ! cmp -s "$dist_dir/$binary_name" "$dl_dir/$binary_name" || ! cmp -s "$dist_dir/$sidecar_name" "$dl_dir/$sidecar_name"; then
			printf 'error: published %s on %s differs from candidate; refusing to overwrite public release\n' "$binary_name" "$tag" >&2
			exit 1
		fi
	done

	printf 'Public release %s already exists with identical verified assets; finishing without writing.\n' "$tag"
	exit 0
fi

if ! grep -qi 'release not found' "$view_err"; then
	printf 'error: gh release view %s failed unexpectedly:\n' "$tag" >&2
	cat "$view_err" >&2
	exit 1
fi

# Fresh release: stage as draft while uploading all 9 assets, verify attachment,
# then publish automatically in the same run (STD-16 R4/R5/R6).
set -- "$installer"
for target in $targets; do
	set -- "$@" "$dist_dir/formation-$target" "$dist_dir/formation-$target.sha256"
done

if [ "$prerelease" = "true" ]; then
	gh release create "$tag" "$@" \
		--repo "$repo" \
		--verify-tag \
		--draft \
		--prerelease \
		--title "Formation $tag" \
		--notes-file "$notes_file"
else
	gh release create "$tag" "$@" \
		--repo "$repo" \
		--verify-tag \
		--draft \
		--title "Formation $tag" \
		--notes-file "$notes_file"
fi

staged_json="$scratch/staged-view.json"
gh release view "$tag" --repo "$repo" --json isDraft,assets > "$staged_json"
if ! verify_asset_set "$staged_json"; then
	printf 'error: staged release %s is missing uploaded assets; aborting before publication\n' "$tag" >&2
	exit 1
fi

if [ "$prerelease" = "true" ]; then
	gh release edit "$tag" --repo "$repo" --draft=false --prerelease --latest=false
else
	gh release edit "$tag" --repo "$repo" --draft=false --latest
fi

printf 'Published Formation %s with all 9 verified assets and CHANGELOG notes.\n' "$tag"
