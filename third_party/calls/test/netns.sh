#!/bin/sh
# Запускає команду в окремому мережевому просторі з однією адресою: рушії з'єднуються між собою, а
# назовні не виходить жоден пакет. WebRTC не бере loopback, тому адреса — на veth.
#
# KG_OWN_DIR — каталог, усі предки якого мусять бути «нашими»: справжній root у цьому просторі —
# «ніхто», а ядро Kilogram не бере каталогу даних, до якого шлях веде через чуже. Корінь тоді —
# власний tmpfs, на який змонтовано все справжнє.
set -eu
if [ "${1:-}" != --inside ]; then
    exec unshare --map-root-user --net --mount -- "$0" --inside "$@"
fi
shift
ip link set lo up
ip link add kg0 type veth peer name kg1
ip addr add 10.77.0.1/24 dev kg0
ip link set kg0 up
ip link set kg1 up

own=${KG_OWN_DIR:-/}
while [ "$own" != / ] && [ "$(stat -c %u "$(dirname "$own")")" = 0 ]; do
    own=$(dirname "$own")
done
if [ "$own" != / ]; then
    mount -t tmpfs tmpfs /mnt
    for entry in /*; do
        if [ -L "$entry" ]; then
            cp -P "$entry" "/mnt$entry"
        elif [ -d "$entry" ] && [ "$entry" != /mnt ]; then
            mkdir "/mnt$entry"
            case $own in
                "$entry"/*) ;;
                *) mount --rbind "$entry" "/mnt$entry" ;;
            esac
        fi
    done
    mkdir -p "/mnt$own"
    mount --rbind "$own" "/mnt$own"
    here=$PWD
    cd /mnt
    pivot_root . .
    umount -l .
    cd "$here"
fi
exec "$@"
