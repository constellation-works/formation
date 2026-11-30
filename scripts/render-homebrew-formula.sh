#!/usr/bin/env bash
# Render only after the public release and both downloaded assets agree.
set -euo pipefail
if [[ $# != 1 || ! $1 =~ ^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]; then
  echo 'usage: render-homebrew-formula.sh vMAJOR.MINOR.PATCH' >&2
  exit 2
fi
tag=$1
version=${tag#v}
repo=https://github.com/constellation-works/formation
work=$(mktemp -d "${TMPDIR:-/tmp}/formation-formula.XXXXXXXX")
trap 'rm -r "$work"' EXIT
curl -fsSL "https://api.github.com/repos/constellation-works/formation/releases/tags/$tag" > "$work/release.json"
jq -e --arg tag "$tag" '.tag_name == $tag and .draft == false and .prerelease == false' "$work/release.json" >/dev/null || {
  echo 'release must be public, stable and match the requested tag' >&2; exit 1;
}
for target in aarch64-apple-darwin x86_64-apple-darwin; do
  asset="formation-$target"
  for name in "$asset" "$asset.sha256"; do
    jq -e --arg name "$name" '[.assets[] | select(.name == $name and .state == "uploaded")] | length == 1' "$work/release.json" >/dev/null || {
      echo "missing or duplicate release asset: $name" >&2; exit 1;
    }
    curl -fsSL "$repo/releases/download/$tag/$name" > "$work/$name"
  done
  digest=$(cat "$work/$asset.sha256")
  [[ $digest =~ ^[0-9a-f]{64}$ ]] || { echo "invalid digest for $asset" >&2; exit 1; }
  actual=$(shasum -a 256 "$work/$asset" | awk '{print $1}')
  [[ $digest == "$actual" ]] || { echo "digest mismatch for $asset" >&2; exit 1; }
  if [[ $target == aarch64* ]]; then arm=$digest; else intel=$digest; fi
done
cat <<RUBY
class Formation < Formula
  desc "Coordinate AI coding sessions across workspaces"
  homepage "$repo"
  version "$version"
  license "MIT"

  on_macos do
    on_arm do
      url "$repo/releases/download/$tag/formation-aarch64-apple-darwin"
      sha256 "$arm"
    end

    on_intel do
      url "$repo/releases/download/$tag/formation-x86_64-apple-darwin"
      sha256 "$intel"
    end
  end

  def install
    odie "Formation Homebrew releases support macOS only. Use install.sh on Linux." if OS.linux?
    bin.install "formation-#{Hardware::CPU.arm? ? "aarch64" : "x86_64"}-apple-darwin" => "formation"
  end

  test do
    assert_equal "formation #{version}", shell_output("#{bin}/formation --version").strip
  end
end
RUBY
