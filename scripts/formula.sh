#!/bin/sh
# Print the Homebrew formula for a release: scripts/formula.sh VERSION DIR
# DIR holds the gw-<target>.tar.gz.sha256 files of that release.
set -eu
version=$1
dir=$2
sha() { cut -d' ' -f1 "$dir/gw-$1.tar.gz.sha256"; }
url="https://github.com/aymendn/gw/releases/download/v$version"
cat <<RUBY
# Written by the release workflow (scripts/formula.sh). Don't edit by hand.
class Gw < Formula
  desc "All your apps for every AI agent, behind one small gateway"
  homepage "https://github.com/aymendn/gw"
  version "$version"
  license "MIT"

  on_macos do
    on_arm do
      url "$url/gw-aarch64-apple-darwin.tar.gz"
      sha256 "$(sha aarch64-apple-darwin)"
    end
    on_intel do
      url "$url/gw-x86_64-apple-darwin.tar.gz"
      sha256 "$(sha x86_64-apple-darwin)"
    end
  end

  on_linux do
    on_arm do
      url "$url/gw-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "$(sha aarch64-unknown-linux-gnu)"
    end
    on_intel do
      url "$url/gw-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "$(sha x86_64-unknown-linux-gnu)"
    end
  end

  def install
    bin.install "gw"
  end

  def caveats
    "Next: gw setup"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/gw --version")
  end
end
RUBY
