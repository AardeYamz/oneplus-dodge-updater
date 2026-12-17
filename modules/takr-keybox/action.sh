#!/system/bin/sh
# action.sh - open the WebUI, or pass a CLI command to ctl.sh.
#   action.sh                 open the WebUI
#   action.sh status|check    same as ctl.sh
#   action.sh install <file>  same as ctl.sh
#   action.sh revert          same as ctl.sh

MODDIR=${0%/*}
[ -d "$MODDIR" ] || MODDIR=/data/adb/modules/takr_keybox
MODID=takr_keybox

case "${1:-}" in
  status|check) exec sh "$MODDIR/ctl.sh" "$1" ;;
  install) shift; exec sh "$MODDIR/ctl.sh" install "${1:-}" ;;
  revert) exec sh "$MODDIR/ctl.sh" revert ;;
esac

if pm path io.github.a13e300.ksuwebui >/dev/null 2>&1; then
  am start -n io.github.a13e300.ksuwebui/.WebUIActivity -e id "$MODID" >/dev/null 2>&1
elif pm path com.dergoogler.mmrl >/dev/null 2>&1; then
  am start -n com.dergoogler.mmrl/.ui.activity.webui.WebUIActivity -e MODID "$MODID" >/dev/null 2>&1
else
  echo "Open this module's WebUI from the KernelSU-Next manager."
fi
