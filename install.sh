#!/usr/bin/env bash
# Keep the existing Linux installation entry point for source checkouts.
set -euo pipefail
exec "$(dirname "$0")/desktop/linux/install.sh" "$@"
