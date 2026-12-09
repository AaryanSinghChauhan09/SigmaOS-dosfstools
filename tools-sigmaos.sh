#!/usr/bin/env bash
# SigmaOS interconnect wrapper for mkfs-fat.
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec "$DIR/target/debug/mkfs-fat" "$@"
