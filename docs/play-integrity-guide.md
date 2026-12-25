# Play Integrity Setup on KernelSU Next — ADB Guide (December 2026)

**Assumes**: KernelSU Next is already installed and working with root access. Device boots normally and `adb shell su` gives you a root shell.

---

## STACK 1: Basic Integrity (Recommended)

Passes MEETS_BASIC_INTEGRITY. Reliable until the keybox expires (see the warning below).

> **Measured on this device** (OnePlus 13, LineageOS 24 / Android 17; see [the troubleshooting log](play-integrity-troubleshooting-log.md)): Basic comes from **TrickyStore-OSS plus an unrevoked keybox**. NeoZygisk alone, and NeoZygisk plus PIF, both returned `deviceIntegrity: {}`. PIF only spoofs the Build fields and added nothing measurable. Do not rely on NeoZygisk + PIF alone.

> **Measure with the standard API.** Read the Device Integrity row of a standard-API checker (kblack "Play Integrity Check", `{}` Json view). Do not judge the device with SPIC: it uses the deprecated classic API and gave false negatives here.

> ⚠️ **A keybox expires.** Check the leaf date of `keybox.xml` before you rely on it. The pool keybox used here expires **2026-12-16 06:14 UTC**, and AlwaysStrong's auto-fetch (`https://evoker.qzz.io/key`) still returned that same key on 2026-12-15. Restoring AlwaysStrong does **not** renew it. After the leaf date the device drops to `deviceIntegrity: {}`, Basic included. This device moved to **T.A.K.R. 65** on 2026-12-15 23:17 UTC; its leaf expires **2026-12-24 22:56 UTC**. See [the log](play-integrity-troubleshooting-log.md) for the keybox audit, the tested entries (65, 66 and 67) and the install steps.

### Prerequisites — Download These Files

| Module                       | Version                | Source                                                       |
| ---------------------------- | ---------------------- | ------------------------------------------------------------ |
| NeoZygisk                    | v2.4                   | https://github.com/JingMatrix/NeoZygisk/releases             |
| TrickyStore-OSS              | v3.1.0                 | https://github.com/beakthoven/TrickyStoreOSS/releases        |
| PlayIntegrityFork (optional) | v19                    | https://github.com/osm0sis/PlayIntegrityFork/releases/latest |
| keybox.xml                   | unrevoked, not expired | your own source                                              |

Also install a **standard-API checker** on the device (kblack "Play Integrity Check"). SPIC is optional and only shows the classic API.

No separate hiding module is needed — NeoZygisk has built-in DenyList hiding via mount namespace switching. If your kernel includes SUSFS, that provides additional kernel-level hiding automatically.

### Step 1: Push modules to the device

```bash
adb push NeoZygisk-v2.4-release.zip /sdcard/
adb push TrickyStoreOSS-v3.1.0.zip /sdcard/
adb push PlayIntegrityFork-v19.zip /sdcard/
adb push keybox.xml /sdcard/
```

### Step 2: Install NeoZygisk

```bash
adb shell su -c "ksud module install /sdcard/NeoZygisk-v2.4-release.zip"
adb reboot
```

Wait for full boot before continuing.

### Step 3: Install TrickyStore-OSS and its keybox

TrickyStore-OSS is what gives Basic on this device. It needs a keybox that Google has not revoked and whose leaf date has not passed.

```bash
adb shell su -c "ksud module install /sdcard/TrickyStoreOSS-v3.1.0.zip"
adb reboot
```

Wait for full boot before continuing. Then put the keybox in place and add GMS to the target list:

```bash
adb shell su -c "cp /sdcard/keybox.xml /data/adb/tricky_store/keybox.xml"
adb shell su -c "chmod 600 /data/adb/tricky_store/keybox.xml"
adb shell su -c "echo 'com.google.android.gms' >> /data/adb/tricky_store/target.txt"
```

TrickyStore-OSS reloads `keybox.xml` live ("Successfully updated 1 keyboxes"), so a keybox swap needs no reboot.

### Step 3b: Install PlayIntegrityFork (optional)

PIF spoofs the Build fields inside GMS. It made no difference to Basic here; take it only if an app reads the Build values.

```bash
adb shell su -c "ksud module install /sdcard/PlayIntegrityFork-v19.zip"
adb reboot
```

On Android 17, osm0sis v19 logged no DEX side in this device's logs, while KOWX712's [INJECT] fork did inject. Install only one PIF.

### Step 4: Configure hiding (NeoZygisk DenyList)

In the KernelSU Next manager app, enable "Umount modules" for any app you want to hide root from (banking apps, Google Wallet, etc.). This tells NeoZygisk to give those apps a clean mount namespace.

Measured here: `com.google.android.gms` **already** has `umount_modules: true` in its KSU App Profile (`ksud profile get com.google.android.gms`), NeoZygisk runs `denylist_enforce=2`, and Basic still passes with PIF injecting into a fresh `gms.unstable` fork (pid confirmed in logcat). Keep GMS's module umount on. The older advice to keep GMS off the DenyList so PIF can inject is **not** what this device runs and is not needed.

### Step 5: Generate a fingerprint with autopif4.sh

```bash
adb shell su -c "sh /data/adb/modules/playintegrityfix/autopif4.sh"
```

This fetches a valid Pixel Beta/Canary fingerprint and writes `custom.pif.prop` automatically.

For a fingerprint that also attempts strong integrity (not guaranteed):

```bash
adb shell su -c "sh /data/adb/modules/playintegrityfix/autopif4.sh --strong"
```

### Step 6: Restart Play Integrity processes

Option A — use killpi.sh (no reboot needed):

```bash
adb shell su -c "sh /data/adb/modules/playintegrityfix/killpi.sh"
```

Option B — just reboot:

```bash
adb reboot
```

### Step 7: Verify

Open a standard-API checker (kblack "Play Integrity Check") and run the check. Read the **Device Integrity row**, or its `{}` Json view (`deviceRecognitionVerdict` plus a fresh `timestampMillis`). Expected results:

- **MEETS_BASIC_INTEGRITY**: PASS
- **MEETS_DEVICE_INTEGRITY**: FAIL (expected: a shared public keybox is not honoured for Device)
- **MEETS_STRONG_INTEGRITY**: FAIL (expected)

SPIC can show `NO_INTEGRITY` here. That is its classic-API false negative, not the device.

Check module logs:

```bash
adb shell su -c "logcat | grep 'PIF/'"
```

For verbose logging:

```bash
adb shell su -c "sed -i 's/verboseLogs=.*/verboseLogs=100/' /data/adb/modules/playintegrityfix/custom.pif.prop"
adb reboot
```

---

## STACK 2: Device + Strong Integrity (Advanced)

Attempts MEETS_DEVICE_INTEGRITY and MEETS_STRONG_INTEGRITY. Depends on unrevoked keyboxes — inherently fragile.

### Prerequisites — Choose Your Attestation Path

**All paths need:**

| Module    | Version | Source                                           |
| --------- | ------- | ------------------------------------------------ |
| NeoZygisk | v2.4    | https://github.com/JingMatrix/NeoZygisk/releases |
| HMA-OSS   | latest  | https://github.com/frknkrc44/HMA-OSS/releases    |

**Option A — TrickyStore-OSS path (recommended):**

| Module                 | Version | Source                                                              |
| ---------------------- | ------- | ------------------------------------------------------------------- |
| TrickyStore-OSS        | v3.1.0  | https://github.com/beakthoven/TrickyStoreOSS/releases               |
| Tricky Addon (KOWX712) | v4.4    | https://github.com/KOWX712/Tricky-Addon-Update-Target-List/releases |
| PlayIntegrityFork      | v19     | https://github.com/osm0sis/PlayIntegrityFork/releases/latest        |

Do **not** use the Enginex0 `tricky-addon-enhanced` fork (v5.53.1): KernelSU Next's own safety check blocks it ("Possible bootloop | Break other modules | Signs of ai-generated code"), and the volume-down confirmation times out. KOWX712's v4.4 installs cleanly.

**Option B — TEESimulator path:**

| Module          | Version | Source                                               |
| --------------- | ------- | ---------------------------------------------------- |
| TEESimulator-RS | latest  | https://github.com/Enginex0/TEESimulator-RS/releases |
| PIF Inject      | v4.9    | https://github.com/KOWX712/PlayIntegrityFix/releases |

Or use **AlwaysStrong** (bundles TEESimulator-RS + PIF into one module) as a convenience alternative.

**Optional — unified management:**

| Module  | Source                                     |
| ------- | ------------------------------------------ |
| Specter | https://github.com/dpejoh/specter/releases |

Specter can manage keybox fetching and fingerprint updates via its WebUI. If you install Specter, it replaces the need for TrickyStore Addon's WebUI.

### Installation: Three Rounds With Reboots

**Round 1 — Zygisk layer:**

```bash
adb push NeoZygisk-v2.4-release.zip /sdcard/
adb shell su -c "ksud module install /sdcard/NeoZygisk-v2.4-release.zip"
adb reboot
```

**Round 2 — Attestation + PIF (choose Option A or B):**

Option A:

```bash
adb push TrickyStoreOSS-v3.1.0.zip /sdcard/
adb push TrickyAddon-KOWX712-v4.4.zip /sdcard/
adb push PlayIntegrityFork-v19.zip /sdcard/
adb shell
su
ksud module install /sdcard/TrickyStoreOSS-v3.1.0.zip
ksud module install /sdcard/TrickyAddon-KOWX712-v4.4.zip
ksud module install /sdcard/PlayIntegrityFork-v19.zip
reboot
```

Option B:

```bash
adb push TEESimulator-RS.zip /sdcard/
adb push PlayIntegrityFix-Inject.zip /sdcard/
adb shell
su
ksud module install /sdcard/TEESimulator-RS.zip
ksud module install /sdcard/PlayIntegrityFix-Inject.zip
reboot
```

**Round 3 — App hiding + optional management:**

```bash
adb push HMA-OSS.zip /sdcard/
adb push Specter.zip /sdcard/          # optional
adb shell
su
ksud module install /sdcard/HMA-OSS.zip
ksud module install /sdcard/Specter.zip   # optional
reboot
```

### Keybox Setup

**If using TrickyStore-OSS (Option A):**

```bash
adb push keybox.xml /sdcard/
adb shell su -c "cp /sdcard/keybox.xml /data/adb/tricky_store/keybox.xml"
adb shell su -c "echo 'com.google.android.gms' >> /data/adb/tricky_store/target.txt"
```

Or use the TrickyStore Addon WebUI (from KSU Next manager) to import a keybox and configure the target list.

**If using Specter:**

Open Specter's WebUI from the KernelSU Next manager module list, tap the Action button. It fetches a keybox (checked against Google's revocation list) and updates the PIF fingerprint automatically.

**If using Option A without Specter:**

Run autopif4.sh for the fingerprint, same as Stack 1:

```bash
adb shell su -c "sh /data/adb/modules/playintegrityfix/autopif4.sh --strong"
```

Reboot, avoid opening Google apps, then test with SPIC.

### Expected Results

- **MEETS_BASIC_INTEGRITY**: PASS
- **MEETS_DEVICE_INTEGRITY**: PASS (if keybox is valid and unrevoked)
- **MEETS_STRONG_INTEGRITY**: May PASS (requires recent security patches on all partitions)

---

## Optional Extras (For Aggressive App Detection)

Only needed if specific apps detect root beyond what NeoZygisk + PIF handle — typically enterprise MDM apps (Company Portal), certain banking apps, or apps that check USB debugging, VBMeta status, etc.

| Module                     | Purpose                                                                                    | Source                                        |
| -------------------------- | ------------------------------------------------------------------------------------------ | --------------------------------------------- |
| Vector                     | LSPosed fork (maintained by JingMatrix, same dev as NeoZygisk) — needed for Xposed modules | https://github.com/JingMatrix/Vector/releases |
| IsolPolicy                 | SELinux policy isolation for hiding — requires Vector                                      | Search GitHub                                 |
| FuseHide                   | Additional filesystem hiding layer                                                         | Search GitHub                                 |
| VBMeta Disguiser           | Hides unlocked VBMeta status                                                               | Search GitHub                                 |
| DuckUSB / SettingsFirewall | Hides USB debugging and developer settings status                                          | Search GitHub                                 |

Install these only if you have a specific app that fails despite Stacks 1 or 2 passing.

---

## Troubleshooting

**Basic was passing and stopped, with no module change:**
The keybox leaf expired. Read its `notAfter` date first; the pool keybox here expires 2026-12-16 06:14 UTC, and T.A.K.R. 65 (now installed) expires 2026-12-24 22:56 UTC. Replace `keybox.xml` and TrickyStore-OSS reloads it live. See [the log](play-integrity-troubleshooting-log.md).

**Basic integrity fails after setup:**
Disable NeoZygisk in KernelSU Next manager → reboot → re-enable it → reboot again. This is a documented fix for KernelSU Next.

**Integrity was passing but stopped working:**
Fingerprints expire roughly every 6 weeks. Re-run autopif4.sh:

```bash
adb shell su -c "sh /data/adb/modules/playintegrityfix/autopif4.sh"
adb shell su -c "sh /data/adb/modules/playintegrityfix/killpi.sh"
```

**Device integrity fails (Stack 2):**
Your keybox may have been revoked by Google, or its leaf date has passed. Check both, then fetch a new one via Specter's WebUI or replace `keybox.xml` manually.

**An app still detects root despite passing integrity:**
Play Integrity and app-level root detection are separate. Add the app to NeoZygisk's DenyList via "Umount modules" in KernelSU Next manager. If it still detects, you may need HMA-OSS to hide the app list, or Vector + IsolPolicy for SELinux-level hiding.

**Module conflicts:**
Install only ONE PIF module (PlayIntegrityFork OR PIF Inject, never both — they use the same module ID). Install only ONE Zygisk implementation. Install only ONE attestation module (TrickyStore-OSS OR TEESimulator-RS, not both).

---

## Important Notes

- **KernelSU Next manager version must match the kernel** — do not upgrade the manager APK independently of the kernel zip.
- **ROM spoofing must be OFF** — if your ROM has built-in Play Integrity or fingerprint spoofing (DerpFest, crDroid, etc.), disable it in ROM settings. Let the modules handle it.
- **Keep GMS's module umount on.** The measured state is `umount_modules: true` for `com.google.android.gms`, and Basic still passes (see Step 4). Do not switch GMS to a root-granted profile.
- **Shamiko is discontinued** — do not install it. NeoZygisk + SUSFS replace its functionality.
- **ZygiskNext is now primarily a Magisk solution** — on KernelSU Next, use NeoZygisk instead.

## Verify All Modules Are Installed

```bash
adb shell su -c "ksud module list"
```

This lists all installed KernelSU modules and their enabled/disabled status.

---

## Microsoft Intune & Enterprise Root Hiding

Intune is significantly harder to fool than consumer apps like banking apps or Google Wallet. It uses **multiple detection layers** beyond just Play Integrity, and a failed check can trigger a **remote device wipe** with no warning.

### How Intune Detects Root (5 Layers)

1. **Play Integrity API** — Admin-configurable at basic, device, or strong level. Actions on failure: warn, block, or wipe.
2. **Intune's own root detection** — Separate "Rooted devices: Block" compliance setting using undisclosed methods beyond Play Integrity.
3. **Microsoft Authenticator built-in detection (2026)** — Requires at minimum MEETS_DEVICE_INTEGRITY. Enabled by default, **no admin opt-out**. Blocks Entra work/school account creation and sign-in on rooted devices.
4. **Samsung Knox attestation** — Vendor-specific hardware check on Samsung One UI 7.0+ / Android 15+ devices.
5. **Microsoft Defender for Endpoint** — If deployed, adds its own native root detection feeding into Intune's device threat level.

### What You Need to Pass Intune

**Minimum viable setup** (Stack 2 + extras):

| Module                              | Purpose                                                               |
| ----------------------------------- | --------------------------------------------------------------------- |
| KernelSU Next **with SUSFS kernel** | SUSFS avoids Magisk "magic mount" detection that trips Company Portal |
| NeoZygisk v2.4                      | Zygisk + DenyList hiding                                              |
| TrickyStore-OSS + valid keybox      | Pass MEETS_DEVICE_INTEGRITY (Authenticator's minimum)                 |
| PlayIntegrityFork v19               | Fingerprint spoofing                                                  |
| HMA-OSS                             | Hide root packages from Microsoft apps                                |
| Vector (LSPosed fork)               | Required by HMA-OSS for Xposed hooks                                  |

**SUSFS is critical for Intune** — multiple XDA/Reddit reports confirm KernelSU Next + SUSFS passes where Magisk fails, because Company Portal specifically detects Magisk's magic mount overlay.

### Configure NeoZygisk DenyList for Microsoft Apps

In KernelSU Next manager, enable "Umount modules" for all of these:

```
com.microsoft.windowsintune.companyportal    # Company Portal
com.azure.authenticator                       # Microsoft Authenticator
com.microsoft.teams                           # Teams
com.microsoft.office.outlook                  # Outlook
com.microsoft.office.officehubrow             # Microsoft 365 app
```

### Configure HMA-OSS

HMA-OSS requires Vector (LSPosed fork) to be installed. After installing both:

1. Open Vector → enable HMA-OSS module → reboot
2. In HMA-OSS, add the Microsoft apps above as **target apps** (apps that should have packages hidden from them)
3. Add these as **hidden packages** (packages to hide from the targets):
   - KernelSU Next manager package
   - Any root file managers (MT Manager, etc.)
   - SPIC and other integrity checker apps
   - Vector/Xposed framework packages
   - Any module manager apps

### Configure TrickyStore-OSS Targets

Add Microsoft apps with `!` suffix for leaf certificate hack mode:

```bash
adb shell su -c "cat >> /data/adb/tricky_store/target.txt << 'EOF'
com.microsoft.windowsintune.companyportal!
com.azure.authenticator!
com.microsoft.teams!
com.microsoft.office.outlook!
com.microsoft.office.officehubrow!
EOF"
adb reboot
```

### Critical Warnings

- **Data wipe risk**: If Intune compliance is set to "Wipe data" on failure and your hiding breaks (after a module update, during early boot before modules load), Intune can **remotely wipe your device without warning**. Back up everything.
- **Authenticator has no opt-out**: Even if your IT admin hasn't configured Intune compliance, Authenticator itself blocks rooted devices from work accounts as of mid-2026.
- **Success is not guaranteed**: Even passing all three Play Integrity levels, Microsoft's undisclosed detection methods may still flag the device. The community reports KernelSU Next + SUSFS as the most reliable path, but nothing is 100%.
- **Work profile workaround**: Some users report that installing Company Portal inside an Android Work Profile or Android 15's Private Space avoids detection. Results are inconsistent — test before relying on this.
