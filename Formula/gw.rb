# Written by the release workflow (scripts/formula.sh). Don't edit by hand.
class Gw < Formula
  desc "All your apps for every AI agent, behind one small gateway"
  homepage "https://github.com/aymendn/gw"
  version "0.1.0"
  license "MIT"

  on_macos do
    on_arm do
      url "https://github.com/aymendn/gw/releases/download/v0.1.0/gw-aarch64-apple-darwin.tar.gz"
      sha256 "e41dd9e61c791323411f5c660c038b54175df3dcd02fab3f82e8cadbb31267c4"
    end
    on_intel do
      url "https://github.com/aymendn/gw/releases/download/v0.1.0/gw-x86_64-apple-darwin.tar.gz"
      sha256 "cd9388a4201420bd37f6b29f522dfe49e1baedf908fd11af1ba76e7e40271cdd"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/aymendn/gw/releases/download/v0.1.0/gw-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "df9c7cc6e0fe55a5b425625f1cd5158fff0776cfe3036d04db308f7b7eed3ccc"
    end
    on_intel do
      url "https://github.com/aymendn/gw/releases/download/v0.1.0/gw-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "ca4bb1240201b309a560d41803d2df034c36f6abfbbef9358f06f9a235d80345"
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
