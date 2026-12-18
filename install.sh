#!/bin/sh
# Install gw.
#
#   curl -fsSL https://raw.githubusercontent.com/aymendn/gw/master/install.sh | sh
#     downloads the latest release for this computer into ~/.local/bin (or $GW_INSTALL).
#
#   ./install.sh   (inside a checkout)
#     rebuilds gw from the source here and reinstalls it with cargo.
#
# Either way a running gw service is stopped, so the next agent starts the new binary.
set -eu

repo=aymendn/gw

stop_old() {
  if command -v gw >/dev/null 2>&1; then
    gw stop >/dev/null 2>&1 || true
  fi
}

from_source() {
  cd "$1"
  stop_old
  # The web page (`gw ui`) is built into the binary. Rebuild it when pnpm is available;
  # otherwise the copy in ui/dist is used.
  if command -v pnpm >/dev/null 2>&1; then
    (cd ui && pnpm install --frozen-lockfile && pnpm run build)
  fi
  cargo install --path . --locked --force
  echo
  echo "Installed: $(command -v gw)"
}

download() {
  case "$(uname -s)" in
    Darwin) os=apple-darwin ;;
    Linux) os=unknown-linux-gnu ;;
    *) echo "gw runs on macOS and Linux only." >&2; exit 1 ;;
  esac
  case "$(uname -m)" in
    arm64 | aarch64) arch=aarch64 ;;
    x86_64 | amd64) arch=x86_64 ;;
    *) echo "No gw build for $(uname -m); build it from source with cargo." >&2; exit 1 ;;
  esac
  name="gw-$arch-$os.tar.gz"
  url="https://github.com/$repo/releases/latest/download/$name"
  dir="${GW_INSTALL:-$HOME/.local/bin}"
  tmp="$(mktemp -d)"
  trap 'rm -rf "$tmp"' EXIT

  echo "Downloading $name"
  curl -fsSL "$url" -o "$tmp/$name"
  curl -fsSL "$url.sha256" -o "$tmp/$name.sha256"
  want="$(cut -d' ' -f1 "$tmp/$name.sha256")"
  if command -v shasum >/dev/null 2>&1; then
    got="$(shasum -a 256 "$tmp/$name" | cut -d' ' -f1)"
  else
    got="$(sha256sum "$tmp/$name" | cut -d' ' -f1)"
  fi
  if [ "$want" != "$got" ]; then
    echo "The download doesn't match its checksum; nothing was installed." >&2
    exit 1
  fi

  tar -xzf "$tmp/$name" -C "$tmp"
  stop_old
  mkdir -p "$dir"
  mv "$tmp/gw" "$dir/gw"
  chmod +x "$dir/gw"
  echo "Installed: $dir/gw ($("$dir/gw" --version))"
  case ":$PATH:" in
    *":$dir:"*) ;;
    *) echo "Add $dir to your PATH, for example: echo 'export PATH=\"$dir:\$PATH\"' >> ~/.zshrc" ;;
  esac
  echo "Next: gw setup"
}

# Run from a checkout of gw: build that. Piped from curl: download a release.
here="$(dirname "$0")"
if [ -f "$here/Cargo.toml" ] && grep -q '^name = "gw"' "$here/Cargo.toml"; then
  from_source "$here"
else
  download
fi
