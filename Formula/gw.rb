# Written by the release workflow (scripts/formula.sh). Don't edit by hand.
class Gw < Formula
  desc "All your apps for every AI agent, behind one small gateway"
  homepage "https://github.com/aymendn/gw"
  version "1.0.0"
  license "MIT"

  on_macos do
    on_arm do
      url "https://github.com/aymendn/gw/releases/download/v1.0.0/gw-aarch64-apple-darwin.tar.gz"
      sha256 "9cca4f3b5a3893d178a0f87a82868e87ab74ce77c45bffcc999b2ed2de6c7cba"
    end
    on_intel do
      url "https://github.com/aymendn/gw/releases/download/v1.0.0/gw-x86_64-apple-darwin.tar.gz"
      sha256 "b9e5a5467d3629014ede296ef976fa5b9e71affde237116b719d73b08cd52dcd"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/aymendn/gw/releases/download/v1.0.0/gw-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "05b2508bb4121d4931cead93822018bf87e9491e7e8505c7cd9d309367931fc2"
    end
    on_intel do
      url "https://github.com/aymendn/gw/releases/download/v1.0.0/gw-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "c44491c5fe836748c7a94b57203f499e2aed4be3cc9b21e35cad6fde25101af2"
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
