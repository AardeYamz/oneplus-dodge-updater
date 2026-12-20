# Withings Health Mate on the rooted OnePlus 13 — what actually blocks it

**Device:** OnePlus 13 (dodge / `CPH2655`), LineageOS 24 / Android 17, KernelSU Next + SUSFS kernel. Current Play Integrity ceiling on this device is **Basic only** — see [play-integrity-guide.md](play-integrity-guide.md) and [play-integrity-troubleshooting-log.md](play-integrity-troubleshooting-log.md).

**App:** Health Mate, package `com.withings.wiscale2`.

---

## Symptom

Health Mate opens to its splash screen, then immediately closes. Google Play shows a brief **"device isn't trusted"** dialog instead of the app.

## Root cause: Google Play **Automatic Integrity Protection** — not the in-app Play Integrity API, and not a root scan

This matters because it changes which lever works. The block is **enforced by the Play Store client (Finsky), not by Withings' own code**. At launch, Play itself runs an anti-tamper / integrity check on the package, the server returns `NOT_TRUSTED`, Play fires its "transfer not trusted" dialog, and the Withings process is killed before its UI ever runs.

That means `target.txt`, HMA-OSS and DenyList hiding **cannot affect this** — they operate on what the *app* can see, and the check here is done by the *Play Store*.

This was newly introduced by the **Withings update to 26.50.1** (versionCode `202612100`, installed 2026-12-18 from `com.android.vending`). Earlier builds did not ship Automatic Integrity Protection, which is why Health Mate worked before.

### Evidence (logcat, 2026-12-20, launch of `com.withings.wiscale2`)

```
Finsky:background: SDT:TS: Received service request from com.withings.wiscale2:202612100, withWrappingKey: true
Finsky:background: SDT:SDR: Requesting PIA token for com.withings.wiscale2:202612100
Finsky:background: SDT:SDR: Saving import result code NOT_TRUSTED for com.withings.wiscale2:202612100
Finsky:background: SDT:TS: Sending response with status NOT_TRUSTED to com.withings.wiscale2:202612100
ActivityTaskManager: START u0 {act=com.google.android.finsky.LAUNCH_TRANSFER_NOT_TRUSTED_DIALOG pkg=com.android.vending ...}
Finsky: SDT:TNTDF: Displaying device not trusted dialog for com.withings.wiscale2
ActivityManager: Process com.withings.wiscale2 (pid ...) has died: fg TOP
```

`SDT` is Play's anti-tamper / integrity service; `TNTDF` is the "transfer not trusted" dialog. The verdict (`NOT_TRUSTED`) is decided **server-side** from the device's Play Integrity token, then enforced by Finsky.

Confirmed not fixable at the app-hiding layer: adding the leaf-hack (`com.withings.wiscale2!`) to `target.txt` and rebuilding the token made **no difference** — still `NOT_TRUSTED`. The result is also independent of lock state (fails locked and unlocked).

---

## Observed device state, 2026-12-20 (why the premise changed)

The verdict on this device is **currently broken — not even Basic passes.** A kblack "Play Integrity Check" returned **every field red**: App Recognition, Basic, Device, Strong and App Licensing all failed (empty verdict), not just Device.

Likely trigger: the mid-December Google updates — **GMS 26.50.31** (updated 2026-12-15) and **Play Store 55.1.11-34** (updated 2026-12-18) — combined with a **stale PIF fingerprint**. The active fingerprint was a Sept-2026 Pixel 6a **CANARY** build (`google/bluejay_beta/bluejay:CANARY/ZP11.260918.007`, patch 2026-10-05); the module's own WebUI had already warned it was outdated.

Soft reloads did **not** restore it: refreshing the fingerprint (autopif pulled a newer `tangorpro` CANARY, patch 2026-12-05) and restarting GMS/DroidGuard both left the verdict all-red. A **reboot** was done to force a clean module re-inject; re-verification is **pending** (device was unplugged before it could be re-checked). `teeBroken=true` (software keybox), keybox **T.A.K.R. 65** still valid until 2026-12-24.

> **So the old doc's premise — "Basic is the normal state here, just add Withings to the target list" — is wrong for this situation on two counts:** (1) the block is Play-enforced Automatic Integrity Protection, not an in-app check or root scan; (2) the verdict had regressed below Basic. Fix the verdict first, then re-evaluate Withings.

---

## Fix, in order

### Step 1 — restore the device Play Integrity verdict to at least Basic

This is prerequisite for everything; while the verdict is empty, *every* Play-protected app fails.

1. **Reboot**, then fully unlock with the PIN (keystore can't attest until the device is unlocked once).
2. Run one standard-API check (kblack "Play Integrity Check", `{}` Json view — **not** SPIC, it false-negatives here). Confirm `MEETS_BASIC_INTEGRITY` is back.
3. If Basic is still empty:
   - **Fingerprint.** The active fingerprint lives in `/data/adb/pif.prop` (the PIF `[INJECT]` native lib reads that path; keep `/data/adb/modules/playintegrityfix/pif.prop` in sync). On this device `autopif.sh` only fetches **Pixel Canary/beta** fingerprints — fine for Basic, but pick the newest one and reboot if a live reload doesn't take. There is no `autopif4.sh` / `killpi.sh` here (older PIF builds had those); this build ships `autopif.sh`, `autopif_ota.sh` and `security_patch.sh`.
   - **Keybox.** Verify **T.A.K.R. 65** (`/data/adb/tricky_store/keybox.xml`) is unrevoked and unexpired (leaf expires **2026-12-24 22:56 UTC** — swap before then, tracked in **#206**). Note the keybox governs **Device** integrity; it is not what makes **Basic** fail.
   - **Never** `pm clear com.google.android.gms` (signs you out of Play; see the log's rule).

### Step 2 — re-test Withings, and find out which verdict it demands

Once Basic is green, launch Health Mate.

- **Opens normally** → done.
- **Still "device isn't trusted"** → Automatic Integrity Protection is requiring more than Basic (in practice **Device** integrity). This device **cannot** reach Device with the free pool keyboxes (Google soft-bans the shared pool for Device; `teeBroken=true` here) — the same wall as the log's "DEVICE Integrity diagnosis" entry and **#206**. No module, PIF, SUSFS or HMA setting changes this.

| Verdict Withings ends up needing | Reachable on this device? |
|---|---|
| `MEETS_BASIC_INTEGRITY` | **Yes** — once the verdict is healthy (Step 1). |
| `MEETS_DEVICE_INTEGRITY` | **No** with a pool keybox — needs a private, unrevoked, Google-honoured keybox (scarce, usually paid). |

### Step 3 — if it demands Device integrity: downgrade + freeze (the practical fallback)

If Step 2 shows Device is required, the reliable fix is to **not run the protected build**:

1. Install the **pre-2026-12-18 Health Mate** APK (a version before Automatic Integrity Protection was enabled). Use a split APK matching the installed splits; verify the signer matches the Play build.
2. **Disable auto-update for Health Mate** in Play (app menu → *Enable auto update* off) so Play doesn't re-install 26.50.1.
3. Accept that it won't update until either this device can meet Device integrity (private keybox) or Withings drops the requirement.

---

## Why `target.txt` / HMA / DenyList don't fix *this* symptom

They are still correct hardening for apps that do their **own** root/package scan — but Automatic Integrity Protection is a Play Store check, so none of them touch it:

- **TrickyStore `target.txt`** forges *key attestation* for an app's own Play Integrity API calls. Automatic Integrity Protection is evaluated by Finsky server-side; the leaf-hack test above confirmed it does nothing here.
- **HMA-OSS / NeoZygisk DenyList** hide root and the app list from a *target app's* probes. Play's check doesn't rely on what Withings can see.

Keep the existing, already-persistent hiding (it helps other apps and other defences); just don't expect it to clear the "device isn't trusted" dialog.

---

## Recommended settings — summary

| Layer | Setting | Value / status |
|---|---|---|
| **Verdict** | Device Play Integrity | **Must read ≥ Basic first** — currently regressed; fix via Step 1 |
| PIF | `/data/adb/pif.prop` fingerprint | current, non-stale (autopif only offers Canary here); keep module copy in sync |
| Keybox | `/data/adb/tricky_store/keybox.xml` | T.A.K.R. 65, unrevoked; swap before 2026-12-24 22:56 UTC (#206). Governs Device, not Basic |
| TrickyStore | `target.txt` | `com.withings.wiscale2` present — but does **not** affect Automatic Integrity Protection |
| NeoZygisk / HMA / SUSFS | hiding | leave as-is (for apps' own root scans); irrelevant to this symptom |
| Play | auto-update for Health Mate | **off** if running a downgraded build (Step 3) |

**Verify:** a kblack check showing Basic green, then launch Health Mate and confirm no "device isn't trusted" dialog.

**Honest limits / open status:**
- As of 2026-12-20 the block is **not resolved**: the device verdict had dropped below Basic and the post-reboot re-check is still pending.
- The real question is whether Withings 26.50.1 accepts **Basic** or insists on **Device**. If Device, this phone can't pass it with pool keyboxes — the fallback is the Step 3 downgrade + update freeze, or a private keybox.
- HMA / DenyList / `target.txt` defeat an app's own root scan, **not** Play's Automatic Integrity Protection, and **not** an empty Play Integrity verdict.
