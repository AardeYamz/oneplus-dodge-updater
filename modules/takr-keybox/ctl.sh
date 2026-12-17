#!/system/bin/sh
# ctl.sh - status check, install and revert for the T.A.K.R. Keybox module.
#
#   ctl.sh status          print the current state as key=value lines
#   ctl.sh check           check the active keybox and T.A.K.R. now, write status.env, notify
#   ctl.sh install <file>  check a keybox file (XML or base64) and install it
#   ctl.sh revert          restore the newest backup
#
# This module never downloads a keybox by itself. T.A.K.R. gates downloads with
# a Cloudflare Turnstile check that only a person in a browser can pass.

MODDIR=${0%/*}
[ -d "$MODDIR" ] || MODDIR=/data/adb/modules/takr_keybox

PATH="$PATH:/data/adb/ksu/bin:/data/adb/ap/bin:/data/adb/magisk"

DATA="${TAKR_DATA_DIR:-/data/adb/takr_keybox}"
TS_DIR="${TRICKY_STORE_DIR:-/data/adb/tricky_store}"
TS_KEYBOX="$TS_DIR/keybox.xml"
BACKUP_DIR="$DATA/backup"
CRL_CACHE="$DATA/crl.json"
TAKR_JSON="$DATA/takr.json"
STATUS_FILE="$DATA/status.env"
LOG="$DATA/ctl.log"
KILLPI="${KILLPI_PATH:-/data/adb/modules/playintegrityfix/killpi.sh}"
TAKR_BASE="https://keybox.kowx712.cc"

INTERVAL=21600
WARN_DAYS=3
NOTIFY=1
CRL_URL="https://android.googleapis.com/attestation/status"
TAKR_API="$TAKR_BASE/api/keyboxes?page=1&limit=50"

# Load defaults, then the module config, then the persistent copy.
[ -f "$MODDIR/config.conf" ] && . "$MODDIR/config.conf"
[ -f "$DATA/config.conf" ] && . "$DATA/config.conf"

mkdir -p "$DATA" "$BACKUP_DIR" 2>/dev/null

BUSYBOX=""
for b in /data/adb/ksu/bin/busybox /data/adb/magisk/busybox /data/adb/ap/bin/busybox; do
  [ -x "$b" ] && BUSYBOX="$b" && break
done
bb() {
  if [ -n "$BUSYBOX" ]; then "$BUSYBOX" "$@"; else "$@"; fi
}

HEX_MODE=""
if command -v xxd >/dev/null 2>&1; then
  HEX_MODE=xxd
elif [ -n "$BUSYBOX" ] && "$BUSYBOX" --list 2>/dev/null | bb grep -q '^xxd$'; then
  HEX_MODE=bxxd
elif command -v od >/dev/null 2>&1; then
  HEX_MODE=od
elif [ -n "$BUSYBOX" ]; then
  HEX_MODE=bod
fi
hex_stream() {
  case "$HEX_MODE" in
    xxd) xxd -p ;;
    bxxd) "$BUSYBOX" xxd -p ;;
    od) od -An -tx1 -v ;;
    bod) "$BUSYBOX" od -An -tx1 -v ;;
    *) cat ;;
  esac
}

log() {
  printf '[%s] %s\n' "$(bb date '+%Y-%m-%d %H:%M:%S')" "$*" >> "$LOG" 2>/dev/null
}
trim_log() {
  [ -f "$LOG" ] || return 0
  bb tail -n 300 "$LOG" > "$LOG.tmp" 2>/dev/null && bb mv -f "$LOG.tmp" "$LOG" 2>/dev/null
  return 0
}
sanitise() {
  printf '%s' "$1" | bb tr -cd 'A-Za-z0-9 ._-'
}
lower() {
  printf '%s' "$1" | bb tr 'A-Z' 'a-z'
}

http_get() {
  if command -v curl >/dev/null 2>&1; then
    curl --connect-timeout 15 -m 60 -fsSL "$1" 2>/dev/null && return 0
  fi
  if [ -n "$BUSYBOX" ]; then
    "$BUSYBOX" wget -T 15 -q -O - "$1" 2>/dev/null && return 0
  fi
  if command -v wget >/dev/null 2>&1; then
    wget -T 15 -q -O - "$1" 2>/dev/null && return 0
  fi
  if command -v toybox >/dev/null 2>&1; then
    toybox wget -T 15 -qO- "$1" 2>/dev/null && return 0
  fi
  return 1
}

to_epoch() {
  # $1 = "YYYY-MM-DD HH:MM:SS" in UTC. Prints seconds since 1970-01-01.
  bb awk -v t="$1" '
    BEGIN {
      split(t, a, /[- :]/)
      y = a[1] + 0; m = a[2] + 0; d = a[3] + 0
      hh = a[4] + 0; mi = a[5] + 0; ss = a[6] + 0
      if (m <= 2) { y -= 1; m += 12 }
      era = int(y / 400)
      yoe = y - era * 400
      doy = int((153 * (m - 3) + 2) / 5) + d - 1
      doe = yoe * 365 + int(yoe / 4) - int(yoe / 100) + doy
      days = era * 146097 + doe - 719468
      print days * 86400 + hh * 3600 + mi * 60 + ss
    }'
}
to_epoch_iso() {
  s="$1"
  s="${s%Z}"
  to_epoch "$(printf '%s' "$s" | bb tr 'T' ' ')"
}

# Print serial=<hex> and expires=<YYYY-MM-DD HH:MM:SS> for the first
# (leaf) certificate in a keybox XML file.
leaf_of() {
  bb awk '
    /<Certificate format/ { if (s) exit; s = 1; next }
    /<\/Certificate>/ { if (s) exit }
    s {
      if ($0 ~ /BEGIN|END/) next
      line = $0
      gsub(/[^A-Za-z0-9+\/=]/, "", line)
      printf "%s", line
    }
  ' "$1" 2>/dev/null |
  bb base64 -d 2>/dev/null |
  hex_stream 2>/dev/null |
  bb tr -d ' \t\r\n' |
  bb awk '
    function hv(c) { return index("0123456789abcdef", tolower(c)) - 1 }
    function rb(   v) {
      v = hv(substr(H, p, 1)) * 16 + hv(substr(H, p + 1, 1))
      p += 2
      return v
    }
    function rlen(   l, n, v, i) {
      l = rb()
      if (l < 128) return l
      n = l - 128
      v = 0
      for (i = 0; i < n; i++) v = v * 256 + rb()
      return v
    }
    function tstr(   i, out) {
      out = ""
      for (i = 1; i <= nlen; i++) out = out sprintf("%c", ch[i])
      return out
    }
    {
      H = tolower($0)
      if (length(H) < 32) exit 1
      p = 1
      if (rb() != 48) exit 1                 # Certificate SEQUENCE
      rlen()
      if (rb() != 48) exit 1                 # tbsCertificate SEQUENCE
      rlen()
      t = rb()
      if (t == 160) { l = rlen(); p += l * 2; t = rb() }   # optional version [0]
      if (t != 2) exit 1                     # serialNumber INTEGER
      l = rlen()
      v = ""
      for (i = 0; i < l; i++) v = v sprintf("%02x", rb())
      sub(/^(00)+/, "", v)
      t = rb(); if (t != 48) exit 1; l = rlen(); p += l * 2   # signature
      t = rb(); if (t != 48) exit 1; l = rlen(); p += l * 2   # issuer
      t = rb(); if (t != 48) exit 1; rlen()                   # validity
      t = rb(); l = rlen(); p += l * 2                        # notBefore
      t = rb(); nlen = rlen()                                 # notAfter
      for (i = 1; i <= nlen; i++) ch[i] = rb()
      d = tstr()
      if (t == 23) {
        yy = substr(d, 1, 2) + 0
        yr = (yy >= 50) ? 1900 + yy : 2000 + yy
        yr = sprintf("%04d", yr)
        rest = substr(d, 3)
      } else if (t == 24) {
        yr = substr(d, 1, 4)
        rest = substr(d, 5)
      } else {
        exit 1
      }
      printf "serial=%s\nexpires=%s-%s-%s %s:%s:%s\n", v, yr, substr(rest, 1, 2), substr(rest, 3, 2), substr(rest, 5, 2), substr(rest, 7, 2), substr(rest, 9, 2)
      ok = 1
    }
    END { if (!ok) exit 1 }
  '
}

parse_keybox() {
  KB_SERIAL=""
  KB_EXPIRES=""
  KB_EXPIRES_EPOCH=""
  out="$(leaf_of "$1" 2>/dev/null)" || return 1
  [ -n "$out" ] || return 1
  KB_SERIAL="$(printf '%s\n' "$out" | bb sed -n 's/^serial=//p' | bb sed -n '1p')"
  KB_EXPIRES="$(printf '%s\n' "$out" | bb sed -n 's/^expires=//p' | bb sed -n '1p')"
  [ -n "$KB_SERIAL" ] || return 1
  [ -n "$KB_EXPIRES" ] || return 1
  KB_EXPIRES_EPOCH="$(to_epoch "$KB_EXPIRES" 2>/dev/null)"
  case "$KB_EXPIRES_EPOCH" in
    ''|*[!0-9]*) KB_EXPIRES_EPOCH=""; return 1 ;;
  esac
  return 0
}

normalise_keybox() {
  src="$1"
  dst="$2"
  rm -f "$dst"
  if bb grep -q '<AndroidAttestation' "$src" 2>/dev/null; then
    cp -f "$src" "$dst" 2>/dev/null
  else
    bb tr -d ' \t\r\n' < "$src" 2>/dev/null | bb base64 -d > "$dst" 2>/dev/null
  fi
  bb grep -q '<AndroidAttestation' "$dst" 2>/dev/null
}
is_keybox() {
  [ -s "$1" ] || return 1
  bb grep -q '<AndroidAttestation' "$1" 2>/dev/null &&
    bb grep -q '<Keybox' "$1" 2>/dev/null &&
    bb grep -q '<PrivateKey' "$1" 2>/dev/null &&
    bb grep -q '<Certificate format' "$1" 2>/dev/null
}

crl_refresh() {
  CRL_OK=0
  tmp="$CRL_CACHE.tmp"
  rm -f "$tmp"
  if http_get "$CRL_URL" > "$tmp" 2>/dev/null && bb grep -q '"entries"' "$tmp" 2>/dev/null; then
    bb mv -f "$tmp" "$CRL_CACHE" 2>/dev/null || cp -f "$tmp" "$CRL_CACHE" 2>/dev/null
    rm -f "$tmp"
    CRL_OK=1
    return 0
  fi
  rm -f "$tmp"
  if [ -s "$CRL_CACHE" ]; then
    CRL_OK=1
    return 0
  fi
  return 1
}
crl_revoked() {
  [ -n "$1" ] && [ -s "$CRL_CACHE" ] && bb grep -q "\"$1\"" "$CRL_CACHE" 2>/dev/null
}

read_current() {
  CUR_STATE=missing
  CUR_SERIAL=""
  CUR_EXPIRES=""
  CUR_EXPIRES_EPOCH=""
  CUR_DAYS=-1
  CUR_REVOKED=0
  if [ ! -f "$TS_KEYBOX" ]; then
    return 0
  fi
  if ! parse_keybox "$TS_KEYBOX"; then
    CUR_STATE=unreadable
    return 0
  fi
  CUR_SERIAL="$KB_SERIAL"
  CUR_EXPIRES="$KB_EXPIRES"
  CUR_EXPIRES_EPOCH="$KB_EXPIRES_EPOCH"
  if crl_revoked "$CUR_SERIAL"; then CUR_REVOKED=1; fi
  rem=$((CUR_EXPIRES_EPOCH - NOW))
  if [ "$rem" -gt 0 ]; then
    CUR_DAYS=$((rem / 86400))
  else
    CUR_DAYS=-1
  fi
  if [ "$CUR_REVOKED" = 1 ]; then
    CUR_STATE=revoked
  elif [ "$rem" -le 0 ]; then
    CUR_STATE=expired
  elif [ "$CUR_DAYS" -le "$WARN_DAYS" ]; then
    CUR_STATE=expiring
  else
    CUR_STATE=ok
  fi
}

tkr_entries() {
  # Print "id<TAB>status<TAB>nearest_expiry" for every entry in a T.A.K.R. list JSON.
  bb awk '
    function getstr(r, key,   pat, m) {
      pat = "\"" key "\":\""
      m = index(r, pat)
      if (m == 0) return ""
      r = substr(r, m + length(pat))
      m = index(r, "\"")
      if (m == 0) return ""
      return substr(r, 1, m - 1)
    }
    function getnum(r, key,   pat, m, rest) {
      pat = "\"" key "\":"
      m = index(r, pat)
      if (m == 0) return ""
      rest = substr(r, m + length(pat))
      sub(/[^0-9].*$/, "", rest)
      return rest
    }
    {
      s = $0
      gsub(/\},\{/, "}\n{", s)
      n = split(s, rec, "\n")
      for (i = 1; i <= n; i++) {
        r = rec[i]
        id = getnum(r, "id")
        st = getstr(r, "status")
        ex = getstr(r, "nearest_expiry")
        if (id != "" && st != "" && ex != "") printf "%s\t%s\t%s\n", id, st, ex
      }
    }
  ' "$1" 2>/dev/null
}

tkr_manufacturer() {
  # $1 = entry id. Prints the RKP manufacturer, cached after the first fetch.
  id="$1"
  cache="$DATA/rkp-$id"
  if [ -s "$cache" ]; then
    bb cat "$cache"
    return 0
  fi
  http_get "$TAKR_BASE/api/keyboxes/$id/rkp" > "$cache.tmp" 2>/dev/null || { rm -f "$cache.tmp"; return 1; }
  m="$(bb sed -n 's/.*"manufacturer":"\([^"]*\)".*/\1/p' "$cache.tmp" 2>/dev/null | bb sed -n '1p')"
  if [ -z "$m" ]; then
    rm -f "$cache.tmp"
    return 1
  fi
  printf '%s\n' "$m" > "$cache" 2>/dev/null
  rm -f "$cache.tmp"
  printf '%s\n' "$m"
}

pick_candidate() {
  CAND_ID=""
  CAND_EXPIRES=""
  CAND_MANUFACTURER=""
  CAND_MATCH=0
  TKR_VALID=0
  [ -s "$TAKR_TSV" ] || return 0
  entries="$(bb awk 'BEGIN { FS = "\t" } $2 == "valid" { print $3 "\t" $1 }' "$TAKR_TSV" 2>/dev/null | bb sort -r 2>/dev/null)"
  [ -n "$entries" ] || return 0
  dev_l="$(lower "$DEVICE_MANUFACTURER")"
  checked=0
  while IFS="$(printf '\t')" read -r ex id; do
    [ -n "$id" ] || continue
    case "$id" in ''|*[!0-9]*) continue ;; esac
    ex_epoch="$(to_epoch_iso "$ex" 2>/dev/null)"
    case "$ex_epoch" in ''|*[!0-9]*) continue ;; esac
    [ "$ex_epoch" -gt "$NOW" ] || continue
    TKR_VALID=$((TKR_VALID + 1))
    if [ -z "$CAND_ID" ]; then
      CAND_ID="$id"
      CAND_EXPIRES="$ex"
    fi
    if [ "$CAND_MATCH" = 0 ] && [ "$checked" -lt 10 ]; then
      checked=$((checked + 1))
      m="$(sanitise "$(tkr_manufacturer "$id" 2>/dev/null)")"
      if [ -n "$m" ]; then
        if [ "$CAND_ID" = "$id" ] && [ -z "$CAND_MANUFACTURER" ]; then
          CAND_MANUFACTURER="$m"
        fi
        if [ -n "$dev_l" ] && [ "$(lower "$m")" = "$dev_l" ]; then
          CAND_ID="$id"
          CAND_EXPIRES="$ex"
          CAND_MANUFACTURER="$m"
          CAND_MATCH=1
        fi
      fi
    fi
  done <<EOF
$entries
EOF
}

notify() {
  msg="$1"
  tag="takr_keybox_$(bb date '+%Y%m%d')"
  if command -v su >/dev/null 2>&1; then
    su -lp 2000 -c "cmd notification post -t 'T.A.K.R. Keybox' '$tag' '$msg'" >/dev/null 2>&1
  elif command -v cmd >/dev/null 2>&1; then
    cmd notification post -t 'T.A.K.R. Keybox' "$tag" "$msg" >/dev/null 2>&1
  fi
  log "notify: $msg"
}

status_val() {
  bb sed -n "s/^$1=//p" "$STATUS_FILE" 2>/dev/null | bb sed -n '1p'
}

do_status() {
  NOW="$(bb date -u +%s)"
  read_current
  checked_at=0
  takr_ok=0
  takr_total=0
  takr_valid=0
  cid=""
  cexp=""
  cman=""
  cmatch=0
  devm=""
  if [ -f "$STATUS_FILE" ]; then
    checked_at="$(status_val checked_at)"
    takr_ok="$(status_val takr_ok)"
    takr_total="$(status_val takr_total)"
    takr_valid="$(status_val takr_valid)"
    cid="$(status_val candidate_id)"
    cexp="$(status_val candidate_expires)"
    cman="$(status_val candidate_manufacturer)"
    cmatch="$(status_val candidate_match)"
    devm="$(status_val device_manufacturer)"
  fi
  cand_better=0
  if [ -n "$cid" ]; then
    ce="$(to_epoch_iso "$cexp" 2>/dev/null)"
    case "$ce" in ''|*[!0-9]*) ce=0 ;; esac
    if [ "$CUR_STATE" != ok ] || [ "$ce" -gt "${CUR_EXPIRES_EPOCH:-0}" ]; then
      cand_better=1
    fi
  fi
  crl_ok=0
  [ -s "$CRL_CACHE" ] && crl_ok=1
  echo "state=$CUR_STATE"
  echo "serial=$CUR_SERIAL"
  echo "expires=$CUR_EXPIRES"
  echo "days_left=$CUR_DAYS"
  echo "revoked=$CUR_REVOKED"
  echo "crl_ok=$crl_ok"
  echo "keybox_path=$TS_KEYBOX"
  echo "checked_at=${checked_at:-0}"
  echo "takr_ok=${takr_ok:-0}"
  echo "takr_total=${takr_total:-0}"
  echo "takr_valid=${takr_valid:-0}"
  echo "candidate_id=$cid"
  echo "candidate_expires=$cexp"
  echo "candidate_manufacturer=$cman"
  echo "candidate_match=${cmatch:-0}"
  echo "candidate_better=$cand_better"
  echo "device_manufacturer=$devm"
  echo "warn_days=$WARN_DAYS"
  echo "interval=$INTERVAL"
}

do_check() {
  NOW="$(bb date -u +%s)"
  DEVICE_MANUFACTURER="$(sanitise "$(getprop ro.product.manufacturer 2>/dev/null)")"
  crl_refresh
  read_current
  TKR_OK=0
  TKR_TOTAL=0
  TKR_VALID=0
  CAND_ID=""
  CAND_EXPIRES=""
  CAND_MANUFACTURER=""
  CAND_MATCH=0
  TAKR_TSV="$DATA/takr.tsv"
  : > "$TAKR_TSV" 2>/dev/null
  rm -f "$TAKR_JSON.tmp"
  if http_get "$TAKR_API" > "$TAKR_JSON.tmp" 2>/dev/null && bb grep -q '"keyboxes"' "$TAKR_JSON.tmp" 2>/dev/null; then
    bb mv -f "$TAKR_JSON.tmp" "$TAKR_JSON" 2>/dev/null || cp -f "$TAKR_JSON.tmp" "$TAKR_JSON" 2>/dev/null
    rm -f "$TAKR_JSON.tmp"
    TKR_OK=1
    tkr_entries "$TAKR_JSON" > "$TAKR_TSV" 2>/dev/null
    TKR_TOTAL="$(bb awk 'match($0, /"total":[0-9]+/) { print substr($0, RSTART + 8, RLENGTH - 8); exit }' "$TAKR_JSON" 2>/dev/null)"
    case "$TKR_TOTAL" in ''|*[!0-9]*) TKR_TOTAL=0 ;; esac
    pick_candidate
  else
    rm -f "$TAKR_JSON.tmp"
  fi
  CAND_BETTER=0
  if [ -n "$CAND_ID" ]; then
    cand_epoch="$(to_epoch_iso "$CAND_EXPIRES" 2>/dev/null)"
    case "$cand_epoch" in ''|*[!0-9]*) cand_epoch=0 ;; esac
    if [ "$CUR_STATE" != ok ] || [ "$cand_epoch" -gt "${CUR_EXPIRES_EPOCH:-0}" ]; then
      CAND_BETTER=1
    fi
  fi
  tmp="$STATUS_FILE.tmp"
  {
    echo "checked_at=$NOW"
    echo "state=$CUR_STATE"
    echo "serial=$(sanitise "$CUR_SERIAL")"
    echo "expires=$CUR_EXPIRES"
    echo "expires_epoch=${CUR_EXPIRES_EPOCH:-0}"
    echo "days_left=$CUR_DAYS"
    echo "revoked=$CUR_REVOKED"
    echo "crl_ok=${CRL_OK:-0}"
    echo "takr_ok=$TKR_OK"
    echo "takr_total=$TKR_TOTAL"
    echo "takr_valid=$TKR_VALID"
    echo "candidate_id=$CAND_ID"
    echo "candidate_expires=$CAND_EXPIRES"
    echo "candidate_manufacturer=$(sanitise "$CAND_MANUFACTURER")"
    echo "candidate_match=$CAND_MATCH"
    echo "candidate_better=$CAND_BETTER"
    echo "device_manufacturer=$DEVICE_MANUFACTURER"
    echo "warn_days=$WARN_DAYS"
    echo "interval=$INTERVAL"
  } > "$tmp" 2>/dev/null
  bb mv -f "$tmp" "$STATUS_FILE" 2>/dev/null || cp -f "$tmp" "$STATUS_FILE" 2>/dev/null
  rm -f "$tmp"
  log "check: state=$CUR_STATE serial=$CUR_SERIAL days=$CUR_DAYS takr_valid=$TKR_VALID candidate=$CAND_ID"
  if [ "$NOTIFY" = 1 ] && [ "$CUR_STATE" != ok ]; then
    case "$CUR_STATE" in
      expiring) why="expires in $CUR_DAYS day(s)" ;;
      *) why="$CUR_STATE" ;;
    esac
    if [ -n "$CAND_ID" ] && [ "$CAND_BETTER" = 1 ]; then
      notify "Keybox $why. T.A.K.R. #$CAND_ID is valid to $CAND_EXPIRES. Open the T.A.K.R. Keybox WebUI to install it."
    else
      notify "Keybox $why. No newer valid T.A.K.R. keybox found now."
    fi
  fi
  trim_log
  return 0
}

do_install() {
  src="$1"
  if [ -z "$src" ] || [ ! -f "$src" ]; then
    echo "ok=0"
    echo "error=No file to install."
    return 1
  fi
  size="$(bb wc -c < "$src" 2>/dev/null | bb tr -cd '0-9')"
  case "$size" in ''|*[!0-9]*) size=0 ;; esac
  if [ "$size" -gt 65536 ] || [ "$size" -eq 0 ]; then
    echo "ok=0"
    echo "error=The file is empty or too large for a keybox."
    return 1
  fi
  norm="$DATA/candidate.xml"
  if ! normalise_keybox "$src" "$norm"; then
    echo "ok=0"
    echo "error=This file is not a readable keybox."
    return 1
  fi
  if ! is_keybox "$norm"; then
    echo "ok=0"
    echo "error=This file is not a complete keybox."
    return 1
  fi
  if ! parse_keybox "$norm"; then
    rm -f "$norm"
    echo "ok=0"
    echo "error=Cannot read the leaf certificate."
    return 1
  fi
  n_serial="$KB_SERIAL"
  n_expires="$KB_EXPIRES"
  n_epoch="$KB_EXPIRES_EPOCH"
  NOW="$(bb date -u +%s)"
  if [ "$n_epoch" -le "$NOW" ]; then
    rm -f "$norm"
    echo "ok=0"
    echo "serial=$n_serial"
    echo "error=This keybox is expired ($n_expires UTC)."
    return 1
  fi
  if [ -f "$TS_KEYBOX" ] && parse_keybox "$TS_KEYBOX"; then
    if [ "$KB_SERIAL" = "$n_serial" ]; then
      rm -f "$norm"
      echo "ok=0"
      echo "serial=$n_serial"
      echo "error=This is the same keybox as the active one."
      return 1
    fi
  fi
  crl_refresh || true
  if [ -s "$CRL_CACHE" ] && crl_revoked "$n_serial"; then
    rm -f "$norm"
    echo "ok=0"
    echo "serial=$n_serial"
    echo "error=This keybox is on Google's revocation list."
    return 1
  fi
  crl_note="checked"
  [ -s "$CRL_CACHE" ] || crl_note="unavailable"
  bpath=""
  if [ -f "$TS_KEYBOX" ]; then
    bpath="$BACKUP_DIR/keybox-$(bb date '+%Y%m%d-%H%M%S').xml"
    if cp -f "$TS_KEYBOX" "$bpath" 2>/dev/null; then
      chmod 600 "$bpath" 2>/dev/null
    else
      bpath=""
    fi
    for old in $(bb ls -1t "$BACKUP_DIR"/keybox-*.xml 2>/dev/null | bb sed -n '11,$p'); do
      rm -f "$old"
    done
  fi
  mkdir -p "$TS_DIR" 2>/dev/null
  if ! (cp -f "$norm" "$TS_KEYBOX.tmp" && chmod 600 "$TS_KEYBOX.tmp" && bb mv -f "$TS_KEYBOX.tmp" "$TS_KEYBOX"); then
    rm -f "$norm" "$TS_KEYBOX.tmp"
    echo "ok=0"
    echo "error=Could not write the keybox."
    return 1
  fi
  rm -f "$norm"
  killpi=0
  if [ -f "$KILLPI" ]; then
    sh "$KILLPI" >/dev/null 2>&1 && killpi=1
  fi
  log "installed keybox serial $n_serial expires $n_expires backup=${bpath:-none}"
  echo "ok=1"
  echo "serial=$n_serial"
  echo "expires=$n_expires"
  echo "crl=$crl_note"
  echo "backup=$bpath"
  echo "killpi=$killpi"
  return 0
}

do_revert() {
  last="$(bb ls -1t "$BACKUP_DIR"/keybox-*.xml 2>/dev/null | bb sed -n '1p')"
  if [ -z "$last" ] || [ ! -f "$last" ]; then
    echo "ok=0"
    echo "error=No backup to restore."
    return 1
  fi
  if ! is_keybox "$last"; then
    echo "ok=0"
    echo "error=The backup is not a readable keybox."
    return 1
  fi
  mkdir -p "$TS_DIR" 2>/dev/null
  if ! (cp -f "$last" "$TS_KEYBOX.tmp" && chmod 600 "$TS_KEYBOX.tmp" && bb mv -f "$TS_KEYBOX.tmp" "$TS_KEYBOX"); then
    rm -f "$TS_KEYBOX.tmp"
    echo "ok=0"
    echo "error=Could not restore the keybox."
    return 1
  fi
  killpi=0
  if [ -f "$KILLPI" ]; then
    sh "$KILLPI" >/dev/null 2>&1 && killpi=1
  fi
  log "restored backup $last"
  echo "ok=1"
  echo "restored=$last"
  echo "killpi=$killpi"
  return 0
}

case "${1:-}" in
  status) do_status ;;
  check) do_check ;;
  install) shift; do_install "${1:-}" ;;
  revert) do_revert ;;
  *)
    echo "usage: $0 status | check | install <file> | revert"
    ;;
esac
