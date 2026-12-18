# Written by the release workflow (scripts/formula.sh). Don't edit by hand.
class Gw < Formula
  desc "All your apps for every AI agent, behind one small gateway"
  homepage "https://github.com/aymendn/gw"
  version "0.2.1"
  license "MIT"

  on_macos do
    on_arm do
      url "https://github.com/aymendn/gw/releases/download/v0.2.1/gw-aarch64-apple-darwin.tar.gz"
      sha256 "0bbd50e0703ca9f0596cb32968d1762eda1ccf53ee7e22c4744dbf256cea180d"
    end
    on_intel do
      url "https://github.com/aymendn/gw/releases/download/v0.2.1/gw-x86_64-apple-darwin.tar.gz"
      sha256 "c9d68b58089666b0fd6dc8cf38e85a70dfdfb06b2e6f01136e12af97e4457541"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/aymendn/gw/releases/download/v0.2.1/gw-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "c62275404ee8b2b452084d377a7e08d8d20c2411256fd84c0268297c820f38af"
    end
    on_intel do
      url "https://github.com/aymendn/gw/releases/download/v0.2.1/gw-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "3477552262f524dfaf09ca437d30d24b7e0e3ba072ae951391b1dec20f017cf1"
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
