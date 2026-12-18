# Written by the release workflow (scripts/formula.sh). Don't edit by hand.
class Gw < Formula
  desc "All your apps for every AI agent, behind one small gateway"
  homepage "https://github.com/aymendn/gw"
  version "0.3.1"
  license "MIT"

  on_macos do
    on_arm do
      url "https://github.com/aymendn/gw/releases/download/v0.3.1/gw-aarch64-apple-darwin.tar.gz"
      sha256 "db61f88cd7df89fcf7b7a2cebfd192e8c139c185448d898006d2217b62680de2"
    end
    on_intel do
      url "https://github.com/aymendn/gw/releases/download/v0.3.1/gw-x86_64-apple-darwin.tar.gz"
      sha256 "beb455b327b3927530d1b95f7d69ea0431a04e5941b9cb85db752936699eac5e"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/aymendn/gw/releases/download/v0.3.1/gw-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "aae2afb10f1c6662ff0518dd3b4989176f345b1043c26a95aa460942d07b7bd7"
    end
    on_intel do
      url "https://github.com/aymendn/gw/releases/download/v0.3.1/gw-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "745764b83f9c8088563c9bbb1715d758fd0abb7ec98ae9d797f85f47caa7e11f"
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
