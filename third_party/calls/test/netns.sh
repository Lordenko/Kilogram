#!/bin/sh
# Запускає команду в окремому мережевому просторі з однією адресою: рушії з'єднуються між собою, а
# назовні не виходить жоден пакет. WebRTC не бере loopback, тому адреса — на veth.
set -eu
if [ "${1:-}" != --inside ]; then
    exec unshare --map-root-user --net -- "$0" --inside "$@"
fi
shift
ip link set lo up
ip link add kg0 type veth peer name kg1
ip addr add 10.77.0.1/24 dev kg0
ip link set kg0 up
ip link set kg1 up
exec "$@"
