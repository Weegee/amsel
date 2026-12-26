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

# Cuts the connection which uses this UDP port, in both directions and for IPv4 and IPv6, and
# brings it back.
net_out() {
    tc qdisc add dev lo root handle 1: prio bands 4 priomap 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0
    tc qdisc add dev lo parent 1:4 handle 40: netem loss 100%
    local prio=0 protocol side
    for protocol in ip ipv6; do
        for side in src_port dst_port; do
            prio=$((prio + 1))
            tc filter add dev lo parent 1: protocol "$protocol" prio "$prio" flower ip_proto udp "$side" "$1" classid 1:4
        done
    done
}
net_back() {
    tc qdisc del dev lo root
}
export -f net_out net_back

# Narrows one direction of a UDP port, "down" from the program or "up" to it, with netem.
#   net_limit 40000 down rate 600kbit delay 30ms limit 40
net_limit() {
    local port=$1 side=src_port prio=0 protocol
    [[ $2 == up ]] && side=dst_port
    shift 2
    tc qdisc add dev lo root handle 1: prio bands 4 priomap 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0
    tc qdisc add dev lo parent 1:4 handle 40: netem "$@"
    for protocol in ip ipv6; do
        prio=$((prio + 1))
        tc filter add dev lo parent 1: protocol "$protocol" prio "$prio" flower ip_proto udp "$side" "$port" classid 1:4
    done
}
export -f net_limit
