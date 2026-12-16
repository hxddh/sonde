#!/usr/bin/env sh
# Integration tests against real S3 implementations.
#
#   scripts/integration.sh [ceph ceph21 rustfs minio]     (default: ceph ceph21 rustfs)
#
# ceph is Ceph 20.2 (Tentacle), ceph21 Ceph 21.2: each its own verdicts.
#
# MinIO no longer publishes images anyone may pull: `minio` is built from its
# source first (tests/integration/minio/Dockerfile, a few minutes).
#
# Starts them with docker compose, waits until they answer, writes the
# scenarios (incomplete uploads, versions, delete markers), and runs the
# live tests of sonde-core (browse, multipart, versions, capacity, the
# guard) and probes (the whole suite, with cleanup) through S3.
set -eu
cd "$(dirname "$0")/.."
services="${*:-ceph ceph21 rustfs}"
compose="docker compose -f tests/integration/docker-compose.yml"
for s in $services; do $compose --profile "$s" up -d --build "$s"; done
targets=""
wait_for() { # name url
  i=0
  until curl -s -o /dev/null -m 3 "$2"; do
    i=$((i + 1)); [ $i -gt 120 ] && { echo "$1 did not start"; $compose logs "$1" | tail -50; exit 1; }
    sleep 2
  done
  # RGW answers before its user exists: wait for a signed request to pass
  sleep 5
}
for s in $services; do
  case "$s" in
    minio) wait_for minio http://127.0.0.1:9000/minio/health/live; targets="$targets;minio=http://127.0.0.1:9000,sondeminio,sondeminio-secret,minio" ;;
    ceph) wait_for ceph http://127.0.0.1:7480; targets="$targets;ceph=http://127.0.0.1:7480,sondeaccess,sondesecret,ceph-rgw" ;;
    ceph21) wait_for ceph21 http://127.0.0.1:7481; targets="$targets;ceph21=http://127.0.0.1:7481,sondeaccess,sondesecret,ceph-rgw" ;;
    rustfs) wait_for rustfs http://127.0.0.1:9100; targets="$targets;rustfs=http://127.0.0.1:9100,rustfsadmin,rustfsadmin,other" ;;
  esac
done
export SONDE_IT_TARGETS="${targets#;}"
cargo test -p sonde-core --test live -- --nocapture
cargo test -p probes --test live -- --nocapture
echo "integration: ok ($SONDE_IT_TARGETS)"
