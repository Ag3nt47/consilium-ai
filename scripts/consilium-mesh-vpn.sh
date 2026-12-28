#!/bin/sh
# Diagnose a Proton VPN/local-mesh conflict and add one reversible host route on macOS.
# This never changes Proton settings, the default route, DNS, or kill-switch policy.
set -eu

action=${1:-check}
peer=${2:-}
peerlink_port=8470
state_dir='/Library/Application Support/io.github.ag3nt47.consilium'
state_file="$state_dir/mesh-vpn-repair.state"

fail() { printf '%s\n' "$*" >&2; exit 1; }

ip_number() {
    old_ifs=$IFS
    IFS=.
    set -- $1
    IFS=$old_ifs
    [ "$#" -eq 4 ] || return 1
    for octet in "$@"; do
        case $octet in ''|*[!0-9]*) return 1;; esac
        [ "$octet" -le 255 ] || return 1
    done
    printf '%s\n' "$((($1 << 24) | ($2 << 16) | ($3 << 8) | $4))"
}

private_peer() {
    number=$(ip_number "$1") || return 1
    first=$(((number >> 24) & 255))
    second=$(((number >> 16) & 255))
    [ "$first" -eq 10 ] ||
        { [ "$first" -eq 172 ] && [ "$second" -ge 16 ] && [ "$second" -le 31 ]; } ||
        { [ "$first" -eq 192 ] && [ "$second" -eq 168 ]; } ||
        { [ "$first" -eq 169 ] && [ "$second" -eq 254 ]; } ||
        { [ "$first" -eq 100 ] && [ "$second" -ge 64 ] && [ "$second" -le 127 ]; }
}

same_subnet() {
    left=$(ip_number "$1") || return 1
    right=$(ip_number "$2") || return 1
    mask_text=$3
    case $mask_text in
        0x*) mask=$((mask_text));;
        *) mask=$(ip_number "$mask_text") || return 1;;
    esac
    [ $((left & mask)) -eq $((right & mask)) ]
}

wired_devices_from_ports() {
    awk -F': ' '/^Hardware Port:/{port=tolower($2)} /^Device:/{if ((port ~ /ethernet/ || port ~ /(^|[^[:alpha:]])lan([^[:alpha:]]|$)/ || port ~ /thunderbolt/) && $2 != "") print $2}'
}

ethernet_devices() {
    /usr/sbin/networksetup -listallhardwareports 2>/dev/null | wired_devices_from_ports
}

direct_device() {
    for device in $(ethernet_devices); do
        line=$(/sbin/ifconfig "$device" 2>/dev/null | awk '/inet /{print $2 " " $4; exit}')
        [ -n "$line" ] || continue
        address=${line%% *}
        mask=${line#* }
        if same_subnet "$address" "$peer" "$mask"; then
            printf '%s\n' "$device"
            return 0
        fi
    done
    return 1
}

route_interface() {
    /sbin/route -n get "$peer" 2>/dev/null | awk '/interface:/{print $2; exit}'
}

show_check() {
    private_peer "$peer" || fail 'Give one private, link-local, or Tailscale IPv4 peer address. Public and broad-subnet repairs are refused.'
    selected=$(route_interface || true)
    direct=$(direct_device || true)
    proton='not detected'
    if /usr/bin/pgrep -if 'ProtonVPN|Proton VPN' >/dev/null 2>&1; then proton='running'; fi
    reachable='no'
    if /usr/bin/nc -G 2 -z "$peer" "$peerlink_port" >/dev/null 2>&1; then reachable='yes'; fi
    printf 'Peer: %s\nPeerLink TCP 8470: %s\nSelected route interface: %s\nDirect Ethernet candidate: %s\nProton VPN: %s\n' \
        "$peer" "$reachable" "${selected:-none}" "${direct:-none}" "$proton"
    if [ "$reachable" = yes ]; then
        printf '%s\n' 'PeerLink is reachable; no repair is needed.'
    elif [ "${selected#utun}" != "$selected" ]; then
        printf '%s\n' 'The peer is routed through a VPN tunnel. In Proton VPN enable Settings > Connection > Allow LAN connections, reconnect, then re-run check.'
    else
        printf '%s\n' 'Keep kill-switch policy unchanged. Run fix with one approved sudo invocation only when a direct Ethernet candidate is shown.'
    fi
}

fix_route() {
    private_peer "$peer" || fail 'Give one private, link-local, or Tailscale IPv4 peer address.'
    [ "$(/usr/bin/id -u)" -eq 0 ] || fail 'fix needs one human-approved sudo invocation for one exact host route.'
    [ ! -e "$state_file" ] || fail "A prior repair exists at $state_file; run undo first."
    device=$(direct_device || true)
    [ -n "$device" ] || fail 'No active physical Ethernet adapter shares the peer subnet; no gateway or broad route was guessed.'
    # Refuse to replace an exact route owned by the VPN or another administrator. A broader VPN
    # route is safely superseded by this /32 route and remains untouched for undo.
    if /usr/sbin/netstat -rn -f inet | awk -v peer="$peer" '$1 == peer { found=1 } END{ exit !found }'; then
        fail 'An exact route for this peer already exists; it was left unchanged.'
    fi
    /bin/mkdir -p "$state_dir"
    umask 077
    pending_state="$state_file.$$"
    printf 'schema=1\npeer=%s\ndevice=%s\n' "$peer" "$device" > "$pending_state"
    if ! /sbin/route -n add -host "$peer" -interface "$device" >/dev/null; then
        /bin/rm -f "$pending_state"
        fail 'macOS refused the exact host route; no state was changed.'
    fi
    if ! /bin/mv -f "$pending_state" "$state_file"; then
        /sbin/route -n delete -host "$peer" -interface "$device" >/dev/null 2>&1 || true
        /bin/rm -f "$pending_state"
        fail 'The repair state could not be saved, so the host route was rolled back.'
    fi
    show_check
}

undo_route() {
    [ "$(/usr/bin/id -u)" -eq 0 ] || fail 'undo needs one human-approved sudo invocation because fix did.'
    [ -f "$state_file" ] || fail "No repair state exists at $state_file."
    schema=$(awk -F= '$1=="schema"{print $2}' "$state_file")
    saved_peer=$(awk -F= '$1=="peer"{print $2}' "$state_file")
    device=$(awk -F= '$1=="device"{print $2}' "$state_file")
    private_peer "$saved_peer" || fail 'The saved state is invalid; nothing was removed.'
    case $device in en[0-9]*|bridge[0-9]*) ;; *) fail 'The saved state is invalid; nothing was removed.';; esac
    [ "$schema" = 1 ] || fail 'The saved state is invalid; nothing was removed.'
    /sbin/route -n delete -host "$saved_peer" -interface "$device" >/dev/null
    /bin/rm -f "$state_file"
    printf '%s\n' 'Removed only the exact Consilium host route recorded by fix.'
}

self_test() {
    private_peer 10.1.2.3
    private_peer 100.64.1.2
    ! private_peer 8.8.8.8
    same_subnet 192.168.4.2 192.168.4.90 0xffffff00
    ! same_subnet 192.168.4.2 192.168.5.90 0xffffff00
    ports=$(printf '%s\n' \
        'Hardware Port: USB 10/100/1000 LAN' 'Device: en4' \
        'Hardware Port: Thunderbolt Bridge' 'Device: bridge0' \
        'Hardware Port: USB WLAN' 'Device: en5' \
        'Hardware Port: Wi-Fi' 'Device: en0' | wired_devices_from_ports)
    [ "$ports" = "$(printf 'en4\nbridge0')" ]
    printf '%s\n' 'consilium-mesh-vpn.sh self-test passed'
}

case $action in
    check) show_check;;
    fix) fix_route;;
    undo) undo_route;;
    self-test) self_test;;
    *) fail 'Usage: consilium-mesh-vpn.sh check PEER_IP | fix PEER_IP | undo | self-test';;
esac
