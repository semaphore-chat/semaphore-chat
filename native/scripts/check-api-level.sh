#!/usr/bin/env bash
# The oldest apiLevel the apps work with (semaphore-core's compat.rs) is never above the one this
# server sends: a higher one would lock every app out of every server.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
min="$(sed -n 's/^pub const MIN_API_LEVEL: i64 = \([0-9]*\);$/\1/p' "${1:-$ROOT/native/crates/semaphore-core/src/compat.rs}")"
server="$(sed -n 's/^export const API_LEVEL = \([0-9]*\);$/\1/p' "${2:-$ROOT/backend/src/instance/api-level.constant.ts}")"
[ -n "$min" ] && [ -n "$server" ] || { echo "check-api-level: a level wasn't found" >&2; exit 1; }
[ "$min" -le "$server" ] || { echo "check-api-level: the apps need level $min, the server sends $server" >&2; exit 1; }
echo "apps need apiLevel $min, the server sends $server"
