#!/usr/bin/env bash
# CI's apt-get install of the packages named, three tries. A mirror that stalls is cut off (the index and the
# download, five and ten minutes each) and asked again; the install itself is never cut off, since a dpkg killed
# mid-configure left the next try refused ("dpkg was interrupted", the tour's packages 2026-12). Each try starts by
# finishing what one before left half done (dpkg --configure -a). The step's timeout-minutes bounds the whole.
#
#   scripts/ci-apt.sh libgtk-4-dev clang ...
set -uo pipefail
[ $# -gt 0 ] || { echo "ci-apt.sh: name the packages" >&2; exit 64; }
as=()
[ "$(id -u)" = 0 ] || as=(sudo)
export DEBIAN_FRONTEND=noninteractive
apt=(apt-get -q -o Acquire::Retries=3 -o Acquire::http::Timeout=30 -o DPkg::Lock::Timeout=120)
for try in 1 2 3; do
  "${as[@]}" dpkg --configure -a || true
  if "${as[@]}" timeout 300 "${apt[@]}" update &&
    "${as[@]}" timeout 600 "${apt[@]}" install -y --download-only "$@" &&
    "${as[@]}" "${apt[@]}" install -y "$@"; then
    exit 0
  fi
  echo "::warning title=apt-get::try $try of 3 failed or stalled; asking again"
  sleep $((try * 15))
done
exit 1
