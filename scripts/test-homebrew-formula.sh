#!/usr/bin/env bash
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/formation-formula-test.XXXXXXXX")
trap 'rm -r "$work"' EXIT
mkdir -p "$work/bin" "$work/assets" "$work/tap/Formula"
for target in aarch64-apple-darwin x86_64-apple-darwin; do
  printf 'fixture %s\n' "$target" > "$work/assets/formation-$target"
  shasum -a 256 "$work/assets/formation-$target" | awk '{print $1}' > "$work/assets/formation-$target.sha256"
done
cat > "$work/bin/curl" <<'MOCK'
#!/usr/bin/env bash
set -eu
url=${!#}
case "$url" in
  https://api.github.com/repos/constellation-works/formation/releases/tags/v1.2.3)
    cat "$FIXTURE/release.json" ;;
  https://github.com/constellation-works/formation/releases/download/v1.2.3/*)
    cat "$FIXTURE/assets/${url##*/}" ;;
  *) exit 1 ;;
esac
MOCK
chmod +x "$work/bin/curl"
export PATH="$work/bin:$PATH" FIXTURE="$work"
jq -n '{tag_name:"v1.2.3", draft:false, prerelease:false, assets:["formation-aarch64-apple-darwin", "formation-aarch64-apple-darwin.sha256", "formation-x86_64-apple-darwin", "formation-x86_64-apple-darwin.sha256"] | map({name:.,state:"uploaded"})}' > "$work/release.json"
arm=$(cat "$work/assets/formation-aarch64-apple-darwin.sha256")
intel=$(cat "$work/assets/formation-x86_64-apple-darwin.sha256")
cat > "$work/expected" <<RUBY
class Formation < Formula
  desc "Coordinate AI coding sessions across workspaces"
  homepage "https://github.com/constellation-works/formation"
  version "1.2.3"
  license "MIT"

  on_macos do
    on_arm do
      url "https://github.com/constellation-works/formation/releases/download/v1.2.3/formation-aarch64-apple-darwin"
      sha256 "$arm"
    end

    on_intel do
      url "https://github.com/constellation-works/formation/releases/download/v1.2.3/formation-x86_64-apple-darwin"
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
"$root/scripts/render-homebrew-formula.sh" v1.2.3 > "$work/tap/Formula/formation.rb"
cmp "$work/expected" "$work/tap/Formula/formation.rb"
"$root/scripts/render-homebrew-formula.sh" v1.2.3 > "$work/rerun"
cmp "$work/rerun" "$work/tap/Formula/formation.rb"
printf '%064d\n' 0 > "$work/assets/formation-aarch64-apple-darwin.sha256"
if "$root/scripts/render-homebrew-formula.sh" v1.2.3 > "$work/bad" 2>/dev/null; then echo 'accepted invalid digest' >&2; exit 1; fi
test ! -s "$work/bad"
cmp "$work/expected" "$work/tap/Formula/formation.rb"
jq '.draft = true' "$work/release.json" > "$work/draft" && mv "$work/draft" "$work/release.json"
if "$root/scripts/render-homebrew-formula.sh" v1.2.3 > "$work/bad" 2>/dev/null; then echo 'accepted draft' >&2; exit 1; fi
test ! -s "$work/bad"
echo 'Homebrew formula fixtures passed'
