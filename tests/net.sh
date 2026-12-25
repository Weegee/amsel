# SPDX-License-Identifier: GPL-3.0-or-later
# shellcheck shell=bash
# A network that leads nowhere: packets to the outside go to a dummy interface and are recorded.
ip link set lo up
ip link add dummy0 type dummy
ip addr add 192.0.2.1/24 dev dummy0
ip addr add 2001:db8::1/64 dev dummy0 nodad
ip link set dummy0 up
ip route add default via 192.0.2.254
ip -6 route add default via 2001:db8::fe dev dummy0
ip neigh add 192.0.2.254 lladdr 02:00:00:00:00:01 dev dummy0
ip -6 neigh add 2001:db8::fe lladdr 02:00:00:00:00:01 dev dummy0
echo "nameserver 192.0.2.253" >/etc/resolv.conf
