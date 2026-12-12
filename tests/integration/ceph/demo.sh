#!/bin/bash
# A one-node Ceph for the integration tests, from Ceph's own image (quay.io/ceph/ceph): a monitor, one OSD kept in
# memory and the RADOS Gateway on :7480, with the S3 user the tests sign as. Ceph's demo images (quay.io/ceph/demo)
# ended with Squid; this is what their `demo` did, for Tentacle and after. Its settings are docker-compose.yml's:
# MON_IP, CEPH_PUBLIC_NETWORK, CEPH_DEMO_UID, CEPH_DEMO_ACCESS_KEY, CEPH_DEMO_SECRET_KEY, RGW_FRONTEND_PORT.
set -euo pipefail
ip="${MON_IP:-$(hostname -i | awk '{ print $1 }')}"
port="${RGW_FRONTEND_PORT:-7480}"
fsid="$(cat /proc/sys/kernel/random/uuid)"
mkdir -p /etc/ceph /var/lib/ceph/mon/ceph-a /var/lib/ceph/osd/ceph-0 /var/lib/ceph/radosgw/ceph-rgw.demo /var/log/ceph /var/run/ceph
cat >/etc/ceph/ceph.conf <<CONF
[global]
fsid = $fsid
mon host = $ip
mon initial members = a
public network = ${CEPH_PUBLIC_NETWORK:-$ip/32}
osd pool default size = 1
osd pool default min size = 1
osd crush chooseleaf type = 0
mon allow pool size one = true
mon warn on pool no redundancy = false
# a test cluster needs little disk: the monitor would refuse to start under 5% free
mon data avail crit = 1
# the OSD's objects in memory: no disk to prepare, gone with the container
osd objectstore = memstore
memstore device bytes = 4294967296
[client.rgw.demo]
rgw frontends = beast port=$port
# SSE-C over plain HTTP, as the probes send it (the demo images allowed it too)
rgw crypt require ssl = false
CONF
ceph-authtool --create-keyring /tmp/mon.keyring --gen-key -n mon. --cap mon 'allow *'
ceph-authtool --create-keyring /etc/ceph/ceph.client.admin.keyring --gen-key -n client.admin \
  --cap mon 'allow *' --cap osd 'allow *' --cap mds 'allow *' --cap mgr 'allow *'
ceph-authtool /tmp/mon.keyring --import-keyring /etc/ceph/ceph.client.admin.keyring
monmaptool --create --add a "$ip" --fsid "$fsid" /tmp/monmap
ceph-mon --mkfs -i a --monmap /tmp/monmap --keyring /tmp/mon.keyring
ceph-mon -i a
uuid="$(cat /proc/sys/kernel/random/uuid)"
osd="$(ceph osd new "$uuid")"
# (its uuid the one the monitor gave the id to: another, or none, and the monitor never lets it up)
ceph-osd -i "$osd" --mkfs --mkkey --osd-uuid "$uuid" --no-mon-config
ceph auth add "osd.$osd" osd 'allow *' mon 'allow profile osd' -i "/var/lib/ceph/osd/ceph-$osd/keyring"
ceph-osd -i "$osd"
ceph auth get-or-create client.rgw.demo mon 'allow rw' osd 'allow rwx' >/var/lib/ceph/radosgw/ceph-rgw.demo/keyring
# the user before the gateway: once it answers, a signed request passes (radosgw-admin makes the zone's pools)
radosgw-admin user create --uid="${CEPH_DEMO_UID:-demo}" --display-name="${CEPH_DEMO_UID:-demo}" \
  --access-key="${CEPH_DEMO_ACCESS_KEY:?}" --secret-key="${CEPH_DEMO_SECRET_KEY:?}" >/dev/null
echo "ceph: the gateway on $ip:$port"
exec radosgw -f -n client.rgw.demo --keyring /var/lib/ceph/radosgw/ceph-rgw.demo/keyring
