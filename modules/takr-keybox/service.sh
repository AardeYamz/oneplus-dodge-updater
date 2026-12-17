#!/system/bin/sh
# service.sh - checks the active keybox and T.A.K.R. on a timer.
# It never downloads or installs a keybox by itself.

MODDIR=${0%/*}
[ -d "$MODDIR" ] || MODDIR=/data/adb/modules/takr_keybox
PATH="$PATH:/data/adb/ksu/bin:/data/adb/ap/bin:/data/adb/magisk"
DATA=/data/adb/takr_keybox
mkdir -p "$DATA"

# Seed the persistent config on the first boot.
[ -f "$DATA/config.conf" ] || cp -f "$MODDIR/config.conf" "$DATA/config.conf" 2>/dev/null

# Wait for boot and for the network to settle.
i=0
while [ "$(getprop sys.boot_completed 2>/dev/null)" != "1" ] && [ "$i" -lt 120 ]; do
  sleep 2
  i=$((i + 1))
done
sleep 30

(
  while true; do
    sh "$MODDIR/ctl.sh" check >/dev/null 2>&1
    INTERVAL=21600
    [ -f "$DATA/config.conf" ] && . "$DATA/config.conf"
    case "$INTERVAL" in ''|*[!0-9]*) INTERVAL=21600 ;; esac
    [ "$INTERVAL" -ge 3600 ] 2>/dev/null || INTERVAL=3600
    sleep "$INTERVAL"
  done
) &
