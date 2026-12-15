#!/usr/bin/env bash
# Bounded, sanitized reporting; no runner policy or control changes.
set -euo pipefail
printf 'kernel=%s\n' "$(uname -r)"
grep '^VERSION_ID=' /etc/os-release
/usr/bin/bwrap --version
if command -v systemctl >/dev/null; then
  systemctl --version | sed -n '1p'
else
  echo 'systemctl version: unavailable'
fi
if command -v WebKitWebDriver >/dev/null; then
  command -v WebKitWebDriver
else
  echo 'WebKitWebDriver is not on PATH'
  # The actual Tauri/WebView launch, not this inventory, enforces availability.
  dpkg-query -L webkitgtk-webdriver 2>/dev/null | grep -E '/WebKitWebDriver[^/]*
for key in kernel.apparmor_restrict_unprivileged_userns kernel.unprivileged_userns_clone user.max_user_namespaces; do
  value="$(sysctl -n "$key" 2>/dev/null || echo unavailable)"
  printf '%s=%s\n' "$key" "$value"
done
if [[ ${1:-} == --delegated ]]; then
  shift
  : "${CHRONOS_CGROUP_PARENT:?delegated test group required}"
  for file in cgroup.controllers cgroup.subtree_control cpu.max memory.max memory.swap.max pids.max; do
    printf '%s=%s\n' "$file" "$(cat "$CHRONOS_CGROUP_PARENT/$file")"
  done
  grep -E '^(Cap(Inh|Prm|Eff|Bnd|Amb)|NoNewPrivs|Seccomp):' /proc/self/status
  # Report only the expected error kinds, not raw launcher output.
  report="$(mktemp)"
  trap 'rm -f "$report"' EXIT
  if timeout 5 /usr/bin/bwrap --unshare-user --unshare-pid --unshare-net \
      --unshare-ipc --unshare-uts --unshare-cgroup --disable-userns \
      --cap-drop ALL --clearenv --ro-bind /usr /usr --ro-bind-try /lib /lib \
      --ro-bind-try /lib64 /lib64 --proc /proc --dev /dev /usr/bin/true 2>"$report"; then
    echo 'diagnostic namespace preflight: passed'
  elif grep -qiE 'permission denied|operation not permitted|no permissions' "$report"; then
    echo 'diagnostic namespace preflight: permission denied'
  else
    echo 'diagnostic namespace preflight: other failure'
  fi
  rm -f "$report"
  trap - EXIT
  # Always run the unchanged authoritative worker readiness probe in the service.
  exec "$@"
fi
 || :
fi
for key in kernel.apparmor_restrict_unprivileged_userns kernel.unprivileged_userns_clone user.max_user_namespaces; do
  value="$(sysctl -n "$key" 2>/dev/null || echo unavailable)"
  printf '%s=%s\n' "$key" "$value"
done
if [[ ${1:-} == --delegated ]]; then
  shift
  : "${CHRONOS_CGROUP_PARENT:?delegated test group required}"
  for file in cgroup.controllers cgroup.subtree_control cpu.max memory.max memory.swap.max pids.max; do
    printf '%s=%s\n' "$file" "$(cat "$CHRONOS_CGROUP_PARENT/$file")"
  done
  grep -E '^(Cap(Inh|Prm|Eff|Bnd|Amb)|NoNewPrivs|Seccomp):' /proc/self/status
  # Report only the expected error kinds, not raw launcher output.
  report="$(mktemp)"
  trap 'rm -f "$report"' EXIT
  if timeout 5 /usr/bin/bwrap --unshare-user --unshare-pid --unshare-net \
      --unshare-ipc --unshare-uts --unshare-cgroup --disable-userns \
      --cap-drop ALL --clearenv --ro-bind /usr /usr --ro-bind-try /lib /lib \
      --ro-bind-try /lib64 /lib64 --proc /proc --dev /dev /usr/bin/true 2>"$report"; then
    echo 'diagnostic namespace preflight: passed'
  elif grep -qiE 'permission denied|operation not permitted|no permissions' "$report"; then
    echo 'diagnostic namespace preflight: permission denied'
  else
    echo 'diagnostic namespace preflight: other failure'
  fi
  rm -f "$report"
  trap - EXIT
  # Always run the unchanged authoritative worker readiness probe in the service.
  exec "$@"
fi
