# Withings Health Mate — getting it working on the rooted OnePlus 13

**Device:** OnePlus 13 (dodge), LineageOS 24 / Android 17, KernelSU Next + SUSFS kernel. Current Play Integrity ceiling on this device is **Basic only** — see [play-integrity-guide.md](play-integrity-guide.md) and [play-integrity-troubleshooting-log.md](play-integrity-troubleshooting-log.md).

**App:** Health Mate, package `com.withings.wiscale2`.

---

## Read this first: HMA is almost certainly the wrong tool here

Hide My Applist (HMA-OSS) **only hides the installed-app list** from the apps you target. This repo's testing is explicit and repeated: HMA-OSS makes **no difference to any Play Integrity verdict** (see the troubleshooting log, Step 4 and the Attempt-2 conclusions). The keybox is the only thing that moved a verdict in every experiment.

So:

- If Withings is blocking you because of a **Play Integrity verdict** ("can't function without Play Integrity" is this case), **HMA will not fix it.** You have to satisfy the verdict it asks for.
- HMA (plus DenyList umount) only helps if Withings is doing its **own** root/package scan — looking for the KernelSU manager, root file managers, integrity-checker apps, etc. That is a *separate* defence from Play Integrity.

Set up both layers below, but don't expect HMA to be what unblocks a Play Integrity message.

---

## Step 1 — find out which verdict Withings actually needs

Run one standard-API check (kblack "Play Integrity Check", `{}` Json view — **not** SPIC, it false-negatives here) and confirm the device's current state. Then decide:

| What Withings needs | Achievable on this device? |
|---|---|
| `MEETS_BASIC_INTEGRITY` | **Yes** — TrickyStore-OSS + an unrevoked keybox. This is the normal state here. |
| `MEETS_DEVICE_INTEGRITY` | **No** with a shared/pool keybox. Google soft-bans the shared pool for Device; needs a **private, unrevoked** keybox (scarce, usually paid). PIF / SUSFS / HMA do not change this. |
| `MEETS_STRONG_INTEGRITY` | No. |

Most consumer health apps enforce **Basic** at most. If Health Mate only wants Basic and it is still failing, the cause is almost always the keybox or the fingerprint (Step 2), not hiding.

> If testing shows Withings insists on **Device** integrity, this device cannot pass it with the free pool keyboxes documented here, and there is no module workaround. The only path is a private hardware-backed keybox Google still honours. Stop here and treat it as the same wall described in the log's "DEVICE Integrity diagnosis" entry.

---

## Step 2 — make Basic solid (the likely fix)

Basic depends on **(a) an unrevoked, unexpired keybox** and **(b) a current PIF fingerprint**. Both expire.

### 2a. Keybox

The active keybox is **T.A.K.R. 65**, leaf expires **2026-12-24 22:56 UTC**. After that Basic drops to `{}`. This is tracked in **issue #206** ("Replace the dodge keybox before T.A.K.R. 65 expires"). If today is on/after the 24th, or a check shows `deviceIntegrity: {}` with no module change, the keybox is the cause.

Swap in a fresh unrevoked keybox (prefer a OnePlus-manufacturer leaf, avoid TABLET device class):

```bash
adb shell su -c "/data/local/tmp/kbswap.sh <new-keybox.xml>"
```

TrickyStore-OSS reloads `keybox.xml` live ("Successfully updated 1 keyboxes") — no reboot. Verify the chain is not on Google's CRL and the leaf `notAfter` is in the future. Fallback T.A.K.R. 67 is staged at `/data/local/tmp/kb_takr67.xml`.

### 2b. Add Withings to the TrickyStore target list

TrickyStore only forges attestation for packages on its target list. GMS is already there; add Health Mate (plain, no `!` first — only use the `!` leaf-hack suffix if the plain entry is not enough):

```bash
adb shell su -c "grep -qx com.withings.wiscale2 /data/adb/tricky_store/target.txt || echo com.withings.wiscale2 >> /data/adb/tricky_store/target.txt"
```

### 2c. Refresh the PIF fingerprint if the whole verdict is empty

Fingerprints expire roughly every 6 weeks; a stale one drops the verdict:

```bash
adb shell su -c "sh /data/adb/modules/playintegrityfix/autopif4.sh"
adb shell su -c "sh /data/adb/modules/playintegrityfix/killpi.sh"
```

**Never** `pm clear com.google.android.gms` (signs you out of Play and breaks the log's rule). Use `killpi.sh`, not the TrickyStore/autofetch Apply button.

---

## Step 3 — hide root from Withings' own checks (the real job for HMA + DenyList)

Do this *in addition* to Step 2. It covers the case where Withings scans for root independently of Play Integrity.

### 3a. NeoZygisk DenyList (mount-namespace hiding)

In the KernelSU Next manager, enable **"Umount modules"** for:

```
com.withings.wiscale2        # Health Mate
com.google.android.gms       # (already on; keep it)
```

### 3b. HMA-OSS scope (requires Vector/LSPosed, already installed)

Add **`com.withings.wiscale2`** as a **target app** in HMA-OSS, and hide at least these packages from it (this mirrors the "ROOT-HIDE (pi3)" template already applied to 87 apps — reuse that template):

- KernelSU Next manager + its WebUI
- root file managers (MT Manager, etc.), Shizuku, Termux
- integrity/detector apps (byxiaorun, Duck Detector, SPIC, kblack, Nikolas, Native Check, App List Detector)
- HMA manager itself, Swift Backup, Root Checker
- the installation-source app (hide where Health Mate was installed from)

### 3c. SUSFS mount hiding (already persistent)

`hide_sus_mnts_for_non_su_procs 1` is set at boot via `/data/adb/post-fs-data.d/99-susfs-hide.sh`, so the `zygisk_vector` dex2oat bind is hidden from non-su processes including isolated zygote probes. Nothing to do; just don't remove it.

---

## Recommended settings — summary

| Layer | Setting | Value |
|---|---|---|
| Keybox | `/data/adb/tricky_store/keybox.xml` | unrevoked, unexpired, OnePlus leaf (swap before 2026-12-24 22:56 UTC — #206) |
| TrickyStore | `target.txt` | add `com.withings.wiscale2` |
| PIF | fingerprint | current (re-run `autopif4.sh` if verdict empties) |
| NeoZygisk | Umount modules | on for `com.withings.wiscale2` (+ keep GMS) |
| HMA-OSS | target | `com.withings.wiscale2`, "ROOT-HIDE (pi3)" template + presets |
| SUSFS | mount hiding | `hide_sus_mnts_for_non_su_procs 1` (already persistent) |
| ROM | built-in spoofing | **off** (let the modules handle it) |

**Verify:** one kblack check showing the verdict level Withings needs (Basic if that's all it asks), then launch Health Mate and confirm it no longer shows the Play Integrity message.

**Honest limits:**
- If Withings requires **Device** integrity, none of the above will pass it on this device — that needs a private keybox. See the log.
- HMA/DenyList only defeat Withings' own root scan, not a Play Integrity verdict.
