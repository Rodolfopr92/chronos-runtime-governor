#!/usr/bin/env bash
# Run only inside a dedicated, delegated transient systemd service.
set -euo pipefail
relative="$(sed -n 's/^0:://p' /proc/self/cgroup)"
case "$relative" in
  */chronos-ci-sandbox.service|*/chronos-ci-crash.service) ;;
  *) echo "Refusing to modify a non-test cgroup: $relative" >&2; exit 1 ;;
esac
root="/sys/fs/cgroup$relative"
mkdir -p "$root/supervisor"
printf '%s\n' "$$" > "$root/supervisor/cgroup.procs"
printf '+cpu +memory +pids\n' > "$root/cgroup.subtree_control"
export CHRONOS_CGROUP_PARENT="$root"
exec "$@"
