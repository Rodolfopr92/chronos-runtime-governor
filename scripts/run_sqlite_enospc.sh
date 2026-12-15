#!/usr/bin/env bash
# Mount only a fresh disposable, size-bounded tmpfs and run as the caller.
set -euo pipefail
[[ $# = 0 ]]
m=$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/chronos-sqlite.XXXXXX")
elevate=()
if [[ $(id -u) != 0 ]]; then
  elevate=(sudo -n)
fi
cleanup() {
  if mountpoint -q -- "$m"; then
    "${elevate[@]}" umount -- "$m"
  fi
  rmdir -- "$m"
}
trap cleanup EXIT
"${elevate[@]}" mount -t tmpfs -o "size=4m,mode=0700,uid=$(id -u),gid=$(id -g),nodev,nosuid,noexec" chronos-sqlite-enospc "$m"
export CHRONOS_SQLITE_ENOSPC_MOUNT="$m"
timeout --kill-after=5s 120s cargo test --locked -p chronos-core --test sqlite_enospc sqlite_wal_commit_recovers_after_real_enospc -- --exact --ignored --nocapture
timeout --kill-after=5s 120s cargo test --locked -p chronos-core --test sqlite_enospc sqlite_wal_checkpoint_recovers_after_real_enospc -- --exact --ignored --nocapture
