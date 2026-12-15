#!/usr/bin/env bash
# Trusted systemd launcher, not an installer or privilege escalation mechanism.
set -euo pipefail
[[ -n "${INVOCATION_ID:-}" && -n "${RUNTIME_DIRECTORY:-}" ]]
relative="$(sed -n 's/^0:://p' /proc/self/cgroup)"
case "$relative" in
  */chronos-craft.service) ;;
  *) echo "Chronos requires its dedicated systemd unit" >&2; exit 1 ;;
esac
root="/sys/fs/cgroup$relative"
service="$1"
worker="$2"
shift 2
[[ "$service" = /* && "$worker" = /* && "$RUNTIME_DIRECTORY" = /* ]]
# Never enable controllers in a cgroup outside this named delegated unit.
mkdir -p "$root/supervisor"
printf '%s\n' "$$" > "$root/supervisor/cgroup.procs"
printf '+cpu +memory +pids\n' > "$root/cgroup.subtree_control"
exec "$service" "$RUNTIME_DIRECTORY" "$worker" "$root" --supervised "$@"
