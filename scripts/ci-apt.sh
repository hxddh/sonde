#!/usr/bin/env bash
# CI's apt-get install of the packages named, three tries. A mirror that stalls is cut off (the index and the
# download, two and four minutes each) and asked again; the install itself is never cut off, since a dpkg killed
# mid-configure left the next try refused ("dpkg was interrupted", the tour's packages 2026-12). Each try starts by
# finishing what one before left half done (dpkg --configure -a). Three stalled tries take about 19 minutes: a
# step's timeout-minutes of 30 leaves the last install its room, never cut off mid-dpkg.
#
#   scripts/ci-apt.sh libgtk-4-dev clang ...
set -uo pipefail
[ $# -gt 0 ] || { echo "ci-apt.sh: name the packages" >&2; exit 64; }
# (sudo resets the environment: the frontend is set on its command line)
as=(env DEBIAN_FRONTEND=noninteractive)
[ "$(id -u)" = 0 ] || as=(sudo DEBIAN_FRONTEND=noninteractive)
apt=(apt-get -q -o Acquire::Retries=3 -o Acquire::http::Timeout=30 -o DPkg::Lock::Timeout=120)
# The runner's own Microsoft source is none of ours, and its index refused every try (403, 2026-12-16): drop it
for list in /etc/apt/sources.list.d/*; do
  [ -f "$list" ] && grep -q 'packages\.microsoft\.com' "$list" && "${as[@]}" rm -f "$list"
done
for try in 1 2 3; do
  "${as[@]}" dpkg --configure -a || true
  if "${as[@]}" timeout 120 "${apt[@]}" update &&
    "${as[@]}" timeout 240 "${apt[@]}" install -y --download-only "$@" &&
    "${as[@]}" "${apt[@]}" install -y "$@"; then
    exit 0
  fi
  echo "::warning title=apt-get::try $try of 3 failed or stalled; asking again"
  sleep $((try * 15))
done
exit 1
