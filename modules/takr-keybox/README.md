# T.A.K.R. Keybox (KernelSU-Next module)

A small module that keeps the Play Integrity keybox fresh from **T.A.K.R.**, the Tricky Addon Keybox Repository at [keybox.kowx712.cc](https://keybox.kowx712.cc).

It has two parts:

- **A background check** (`service.sh`): checks the active keybox (`/data/adb/tricky_store/keybox.xml`) against Google's revocation list and its leaf expiry. It also asks the T.A.K.R. list API for the best valid entry. It posts a notification when the keybox expires within `WARN_DAYS`, is expired, is revoked, is missing, or cannot be read.
- **A WebUI**: shows the active keybox and the best T.A.K.R. entry. Tap **Open T.A.K.R.** to load the T.A.K.R. site inside the module page. Pick a keybox there; the page sends the download link back to the module (T.A.K.R.'s [documented iframe integration](https://github.com/KOWX712/Tricky-Addon-Update-Target-List/blob/main/webui/src/keybox/repo/repo-api.md)). The module downloads it, checks it, backs up the old key, installs the new one, and runs `killpi.sh`.

## Why the WebUI is needed

T.A.K.R. protects downloads with a Cloudflare Turnstile check. Its download API needs a token that only the browser page gets after the check. The list API (`/api/keyboxes`) and the RKP details API are open, but the keybox files are not. **This module does not bypass the check.** A person picks the keybox in the T.A.K.R. page. If the embedded page does not load on your phone, open `https://keybox.kowx712.cc` in a normal browser, download `keybox.xml`, and use **Install from file** in the module WebUI.

## Requirements

- KernelSU-Next (or another KernelSU build with module WebUI support).
- TrickyStore-OSS or Tricky Store, with its keybox at `/data/adb/tricky_store/keybox.xml`.
- A `killpi.sh` at `/data/adb/modules/playintegrityfix/killpi.sh` (optional; the install works without it, and it only refreshes the Play Integrity cache).
- `curl`, or a fallback `wget`/busybox for the checks.

## Install

Zip the contents of this folder (`module.prop` must be at the zip root), then flash the zip in the KernelSU-Next manager and reboot:

```bash
cd modules/takr-keybox
zip -r ../../takr-keybox.zip . -x 'README.md'
```

On Windows:

```powershell
Compress-Archive -Path modules\takr-keybox\* -DestinationPath takr-keybox.zip
```

After the reboot, the module copies its defaults to `/data/adb/takr_keybox/config.conf`. It starts a check 30 seconds after boot, then every `INTERVAL` seconds.

## Use

1. Open the module's **WebUI** from the KernelSU-Next manager (the Action button opens it too, when KsuWebUIStandalone or MMRL is installed).
2. Read the **Active keybox** card. **Open T.A.K.R.** opens the repository inside the page.
3. Tap a keybox in the T.A.K.R. page and complete the Cloudflare check if it appears. The module downloads it, validates it, backs it up, installs it, and runs `killpi.sh`.
4. Run **one** kblack "Play Integrity Check" and read the Device Integrity row. Do not use SPIC.

Notes:

- The module rejects a file that is not a keybox, cannot be parsed, is expired, is on Google's revocation list, or has the same leaf serial as the active keybox. It does **not** run `pm clear com.google.android.gms` and does **not** reboot.
- **Revert backup** restores the newest file from `/data/adb/takr_keybox/backup/` (tap twice to confirm). The last 10 backups are kept.
- These are shared public keyboxes: expect **Basic** only. Device and Strong need a private keybox.
- The background check never downloads or installs a keybox by itself, because T.A.K.R. needs the person in the browser.

## Command line

```bash
adb shell su -c "sh /data/adb/modules/takr_keybox/ctl.sh status"
adb shell su -c "sh /data/adb/modules/takr_keybox/ctl.sh check"
adb shell su -c "sh /data/adb/modules/takr_keybox/ctl.sh install /data/local/tmp/keybox.xml"
adb shell su -c "sh /data/adb/modules/takr_keybox/ctl.sh revert"
```

`status` prints `key=value` lines (state, serial, expiry, days left, CRL state, best T.A.K.R. entry). `check` refreshes the CRL and the T.A.K.R. list, writes `status.env`, and posts a notification when a refresh is needed. `install` prints `ok=1` or `ok=0` with `error=...`.

## Settings

`/data/adb/takr_keybox/config.conf`:

| Key | Default | Meaning |
|---|---|---|
| `INTERVAL` | `21600` | Seconds between background checks. Minimum `3600`. |
| `WARN_DAYS` | `3` | Notify when the leaf expires within this many days. |
| `NOTIFY` | `1` | `1` posts a notification; `0` turns notifications off. |
| `CRL_URL` | Google attestation status URL | Google's revocation list. |
| `TAKR_API` | `https://keybox.kowx712.cc/api/keyboxes?page=1&limit=50` | T.A.K.R. list API. |

## Files

| Path | Purpose |
|---|---|
| `/data/adb/modules/takr_keybox/` | Module scripts and WebUI. |
| `/data/adb/tricky_store/keybox.xml` | Active keybox (read and written). |
| `/data/adb/takr_keybox/config.conf` | Persistent settings. |
| `/data/adb/takr_keybox/status.env` | Result of the last check. |
| `/data/adb/takr_keybox/ctl.log` | Log of checks and installs (last 300 lines). |
| `/data/adb/takr_keybox/backup/` | Previous keyboxes. |

## Limits

- T.A.K.R. can add or remove entries at any time. The module only reports what the list API returns.
- The leaf expiry date is read from the first certificate in the keybox. The CRL check is best-effort: if Google's list cannot be reached, the module still installs a keybox with valid structure and expiry and says the CRL was not checked.
- The RKP manufacturer match compares the T.A.K.R. entry's RKP manufacturer with `ro.product.manufacturer`. A match avoids a manufacturer mismatch in local detectors such as Duck Detector; it does not change the Play Integrity verdict.
- Only one keybox source (T.A.K.R.) is supported on purpose. For the `evoker.qzz.io` pool, use a different tool.

## Credit

- [KOWX712/Tricky-Addon-Update-Target-List](https://github.com/KOWX712/Tricky-Addon-Update-Target-List): the T.A.K.R. site and its iframe `postMessage` protocol (`webui/src/keybox/repo/repo-api.md`).
- [KernelSU](https://kernelsu.org/guide/module-webui.html) / KernelSU-Next: the module WebUI and the `window.ksu.exec` bridge.
