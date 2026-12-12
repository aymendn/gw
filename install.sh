#!/usr/bin/env bash
# Rebuild gw from this checkout, reinstall it, and stop any running service
# so the next client starts the new binary.
set -euo pipefail
cd "$(dirname "$0")"

# Stop the old service first (ignore errors: it may not be running).
if command -v gw >/dev/null 2>&1; then
  gw stop >/dev/null 2>&1 || true
fi

# The web page (`gw ui`) is built into the binary. Rebuild it when Node is around;
# otherwise the copy in ui/dist is used.
if command -v npm >/dev/null 2>&1; then
  (cd ui && npm ci --silent && npm run build --silent)
fi

cargo install --path . --locked --force

echo
echo "Installed: $(command -v gw)"
