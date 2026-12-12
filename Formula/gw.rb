# Written by the release workflow (scripts/formula.sh). Don't edit by hand.
class Gw < Formula
  desc "All your apps for every AI agent, behind one small gateway"
  homepage "https://github.com/aymendn/gw"
  version "0.1.1"
  license "MIT"

  on_macos do
    on_arm do
      url "https://github.com/aymendn/gw/releases/download/v0.1.1/gw-aarch64-apple-darwin.tar.gz"
      sha256 "3b8413d86dd5c42e36ccf5d1c2cedbe02636e19735ba9d6c563c44ceeef9bff9"
    end
    on_intel do
      url "https://github.com/aymendn/gw/releases/download/v0.1.1/gw-x86_64-apple-darwin.tar.gz"
      sha256 "12c3423c963991649c7d126eac87a99121cdbe552f05c2b2ea11cef5fd265eaf"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/aymendn/gw/releases/download/v0.1.1/gw-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "11bfed89dadfb24fe57888642b40167a5329f3d55ccfbe4552d14d8b4734ae90"
    end
    on_intel do
      url "https://github.com/aymendn/gw/releases/download/v0.1.1/gw-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "48008289fa919526edd0dd249b0984f74079290ee55298c92070b34e51e0f13a"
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
