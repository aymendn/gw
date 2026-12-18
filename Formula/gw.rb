# Written by the release workflow (scripts/formula.sh). Don't edit by hand.
class Gw < Formula
  desc "All your apps for every AI agent, behind one small gateway"
  homepage "https://github.com/aymendn/gw"
  version "0.3.0"
  license "MIT"

  on_macos do
    on_arm do
      url "https://github.com/aymendn/gw/releases/download/v0.3.0/gw-aarch64-apple-darwin.tar.gz"
      sha256 "f57425eadb04ad8f249d954ca9cc7f80f58d0becfd4a4723503bc3e077f22030"
    end
    on_intel do
      url "https://github.com/aymendn/gw/releases/download/v0.3.0/gw-x86_64-apple-darwin.tar.gz"
      sha256 "f75d6cbef20375c84f8d4dfd4130cf1be3c1f16208bf633c5eb549a1b3333c86"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/aymendn/gw/releases/download/v0.3.0/gw-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "4d089e2f2a92466ef3d33d5c47680695f52de0e7dfa2957609446903e344f4e9"
    end
    on_intel do
      url "https://github.com/aymendn/gw/releases/download/v0.3.0/gw-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "71685d4fcd3c23e059d4e0c360168f6d267c3eca8773ee5053ddbf90242619b1"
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
