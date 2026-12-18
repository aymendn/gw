# Written by the release workflow (scripts/formula.sh). Don't edit by hand.
class Gw < Formula
  desc "All your apps for every AI agent, behind one small gateway"
  homepage "https://github.com/aymendn/gw"
  version "0.2.2"
  license "MIT"

  on_macos do
    on_arm do
      url "https://github.com/aymendn/gw/releases/download/v0.2.2/gw-aarch64-apple-darwin.tar.gz"
      sha256 "062d3959d70144a0a127359a4607bfe7c8a9e7590022270f9d1891c5c7c810ac"
    end
    on_intel do
      url "https://github.com/aymendn/gw/releases/download/v0.2.2/gw-x86_64-apple-darwin.tar.gz"
      sha256 "19aeea1f0f27b38395cc45992cb64bbd0c3b2a09055745040f4c0933ba0c21c7"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/aymendn/gw/releases/download/v0.2.2/gw-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "258f503c8ce8febca252df998b6cda99cd7f51074bec0fdf3afec550afd95ea4"
    end
    on_intel do
      url "https://github.com/aymendn/gw/releases/download/v0.2.2/gw-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "8c7aff300c4ab5fc988c393c2f011991f2588cbf3c753047858514aba91dd51d"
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
