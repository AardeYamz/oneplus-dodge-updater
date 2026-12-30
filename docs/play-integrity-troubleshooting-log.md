# Play Integrity Troubleshooting Log — 2026-12-13

**Device:** OnePlus 13 (CPH2655, codename dodge)
**ROM:** LineageOS, Android 17
**Root:** KernelSU Next

## Current Status — 2026-12-15

> ⚠️ **Read this log bottom-up.** The newest findings are at the bottom, and the sections that later turned out wrong are marked **SUPERSEDED** where they stand. The setup guide is [play-integrity-guide.md](play-integrity-guide.md). Most "FAIL" readings in the first half of this log were **SPIC false-negatives** (deprecated classic API + 429 throttling). Do NOT trust them.

> ⚠️ **The pool keybox dies on 2026-12-16 06:14 UTC. It is no longer in use.** The active keybox is now **T.A.K.R. 65** (leaf serial `9b7c9a4fee3498ea378e191481d13ba0`), installed on 2026-12-15 at 23:17 UTC. Its leaf expires **2026-12-24 22:56 UTC**. Re-checked on **2026-12-16 at 02:29 UTC**: `https://evoker.qzz.io/key` still serves the same pool key (`90e5560dc356e8d28f3db490f1ae1f3a`, expires 06:14:28 UTC) and it is not on Google's CRL. So **restoring AlwaysStrong does not renew it** — its hourly auto-fetch returns the same key. The T.A.K.R. list still has 67 entries; entries 65, 66 and 67 are unchanged. All three gave Basic only when tested. **Next expiry: 2026-12-24 22:56 UTC** — install a newer keybox before then. On 2026-12-17 02:27 UTC the pool URL served a new key (`74a005e198911d4c36724f7dbb68a9bf`, expires 2026-12-20 06:17 UTC, not on the CRL). See the keybox replacement audit, the keybox swap updates and the auto-refresh recipe below.

- **MEETS_BASIC_INTEGRITY**: ✅ **PASS** — verified via **kblack "Play Integrity Check"** (`com.kblack.demo_play_integrity_api`, current STANDARD Integrity API) Device Integrity row, fresh check 13:02. Re-checked at **23:19 UTC** with the T.A.K.R. 65 keybox: still PASS.
- **MEETS_DEVICE_INTEGRITY**: FAIL — **server-side**. Keybox is valid + unrevoked (full chain checked vs Google CRL) and the local attestation stack works; Google **soft-bans the shared `@keyboxstrong` pool keybox** for Device. Fix = a **PRIVATE, unrevoked keybox**; module choice is irrelevant.
- **MEETS_STRONG_INTEGRITY**: FAIL — same keybox-provenance reason (+ needs genuine hardware TEE).
- **Current config (2026-12-16):** susfs kernel (hot-YUser 6.6.144, SUSFS v2.4.0) with KernelSU-Next API 7 and persistent mount hiding; the Play Integrity stack runs the **T.A.K.R. 65** keybox since 2026-12-15 23:17 UTC (it replaced the pool keybox). Earlier states in this doc ran AlwaysStrong v1.0.5 and the pool keybox; every state here gives Basic and nothing more.
- **⚠️ How to measure:** use **kblack's Device Integrity ROW** (standard API), NOT SPIC (deprecated classic API → false negatives) and NOT kblack's composite "score" (App+Licensing pass regardless of root, so ~60 ≠ Basic).
- **The old "regression 60→0" was a MISREAD:** the 60 is kblack's composite; Basic was passing on the standard API throughout. Root-hiding / SUSFS / kernel flash were **never needed for Basic** (su-visibility was a red herring).

---

## SESSION HANDOFF — 2026-12-14 ~04:50 (history)

> **SUPERSEDED — read the bottom of this doc instead.** The 429-era readings and the "PIF DEX dead on A17" root cause below were replaced later the same day: Basic passes on the standard API (13:02), and SPIC was the false negative. The operational notes still hold: never `pm clear com.google.android.gms`, use `killpi.sh`.

**Device build now:** OnePlus 13 CPH2655, Android **17 / API 37**, security patch **2026-12-01**, bootstate green, vbmeta locked. Build fingerprint (real): `OnePlus/CPH2653EEA/OP5D55L1:16/BP2A.250605.015/...`.

### ⚠️ Blocked on a Google-side RATE LIMIT right now — cannot read a true verdict

Last integrity request pipeline ran end-to-end but Google returned **HTTP 429**:

```
PlayCore IntegrityService: requestIntegrityToken(...)
TrickyStoreOSS: Requested KeyPair alias: integrity.api.key.alias
Finsky: Integrity key attestation record generated successfully.
Volley: Unexpected response code 429 for https://play-fe.googleapis.com/fdfe/integrity
Finsky: requestIntegrityToken() failed — IntegrityException
```

- The integrity-checker app (`gr.nikolasspyr.integritycheck`) shows all-Fail with an **empty json_response** — that is the 429 signature, **not a real verdict**. Ignore all-Fail readings until the JSON is populated.
- **Every check resets the cooldown.** Do NOT spam CHECK. Wait 30–60 min (longer safer), then run ONE check.

### ⚠️ Do NOT use `pm clear com.google.android.gms`

This session did, and it invalidated auth for **all 6 Google accounts** (`BAD_AUTHENTICATION` ×11 in log). User re-signed in; recovered to ×2. To refresh integrity use the gentle path instead:

```
adb shell su -c "sh /data/adb/modules/playintegrityfix/killpi.sh"
```

(at most `pm clear com.google.android.gms.unstable` + `rm -rf .../app_dg_cache`, never the whole GMS package).

### Changes made this session

1. **Re-enabled PIF** (`ksud module enable playintegrityfix`) — was disabled at session start.
2. **Aligned PIF `custom.pif.prop`** to match TrickyStore's `pif.prop` = **Pixel 6a / bluejay / SDK 32** (was Pixel 11 / cubs / **SDK 37**, which wrongly triggers RKP). Backup saved as `custom.pif.prop.bak.<epoch>`. Both configs now consistent on bluejay SDK 32.

### Confirmed root cause (strong evidence, not yet verdict-proven due to 429)

- With PIF enabled + verboseLogs=100, logcat inside GMS (uid 10150) shows **`PIF/Native`** rewriting `ro.build.fingerprint` → bluejay, BUT **zero `PIF/Java` / `PIF/Service` entries** anywhere.
- `android.os.Build.FINGERPRINT`/`MODEL` are Java constants **preloaded in zygote** before PIF's native hook runs after fork. Only PIF's **Java/DEX** side can reflectively overwrite them in GMS. It never injects → DroidGuard still reads real CPH2655.
- NeoZygisk IS injecting (PIF native lib loads into GMS), so this is NOT a Zygisk-doesn't-load problem; it's PIF v19's DEX companion failing on A17/API37. v19 > v17 (the version blogs say fixed A17 Build spoof), yet DEX still silent here.
- `teeBroken=true` → TrickyStore-OSS serves **software** attestation only → **Device/Strong structurally impossible** on this stack regardless of Build spoof.
- Keybox TAKR 64 is EC, 5-cert, **not revoked**. The `RSA key size ... got 1024/512` certgen errors are **STALE** (~15h old, prior keybox) — not a current issue.

### Next steps (in order)

1. **Wait out the 429**, then one clean check (killpi, not pm clear). If verdict comes back with a POPULATED JSON and Basic still FAIL → PIF v19 DEX confirmed dead on A17.
2. If dead, two options:
   - **Roll back to AlwaysStrong** (Path B below) — proven Basic (score 60) on this device; its bundled patched PIF handled injection. Best bet for reliable Basic.
   - Or try **KOWX712 PlayIntegrityFix [INJECT]** fork (different DEX injection, claims A17 support; same module id — must replace PIF). https://github.com/KOWX712/PlayIntegrityFix/releases
3. Device/Strong needs a working TEE: add **TEESimulator-RS** (fixes `teeBroken`) — but only after Basic is solid.

### Context flags

- **Microsoft Work account (Intune) present** on device → per guide's Intune section, prolonged integrity failure can trigger compliance actions/wipe. Not new, but get Basic green promptly.
- adb-over-PowerShell mangles single quotes in `su -c "sed '...'"`; push a script to `/data/local/tmp/` and run it instead.

### UPDATE 2026-12-14 ~08:50 — KOWX712 inject fork tried, STILL FAILS

- Swapped osm0sis PIF v19 → **KOWX712 PlayIntegrityFix [INJECT] v4.9-inject-s** (same module id `playintegrityfix`; ships own `classes.dex` + zygisk libs; reads `pif.prop`, not `custom.pif.prop`). SHA256 of zip `bc7a9d92638a6bd90a41b70d3aaf86bc549dd8d3a1e5e901b315a6c425852697`.
- Fetched fresh fingerprint via its `autopif.sh` → **Pixel Tablet / tangorpro CANARY ZP11.261016.008, patch 2026-11-05, SDK 33**. NOTE: autopif writes to `/data/adb/pif.prop` but NOT the module's `pif.prop` — had to `cp` it over manually.
- **Result (verified foreground, real verdict): all three FAIL.** Token obtained cleanly (TrickyStore serves `integrity.api.key.alias`, Finsky "attestation record generated successfully", no 429), verdict still Fail/Fail/Fail. osm0sis v19 also gave real Fail×3 at 08:35.
- **Refined root cause (SUPERSEDED — see CORRECTION at end):** ~~the blocker is that attestation is software-only (teeBroken); DroidGuard rejects software attestation even for Basic; AlwaysStrong worked because it bundled TEESimulator-RS.~~ **This was WRONG.** Basic integrity does NOT use hardware attestation/keybox/TEE at all, so software-only attestation and teeBroken cannot cause a Basic failure. The real cause is root detection (see 09:10 correction block). TEESimulator is irrelevant to Basic.
- **Next lever (evidence-based):** the TEESimulator-RS path. Install **TEESimulator-RS v6.0.1-282** (Enginex0) and **disable TrickyStore-OSS** (only one attestation provider allowed), keep a PIF for Build spoof — i.e. rebuild Stack 2 Option B / the AlwaysStrong architecture. Or reinstall packaged AlwaysStrong (proven Basic on this exact device). Device/Strong still also needs a valid unrevoked keybox.
- Checker app `gr.nikolasspyr.integritycheck`: decode is flaky (sometimes shows "Unknown" = its own server/network, not device). Drive via `am start .../.MainActivity`, tap check_btn, read `integrity_icon` content-desc from uiautomator dump; verify app is foreground (`dumpsys window | grep mCurrentFocus`) before trusting a read.

### UPDATE 2026-12-14 ~09:00 — TEESimulator-RS path tried; definitive verdict = NO_INTEGRITY

- Installed **TEESimulator-RS v6.0.1-282 Release** (Enginex0). It installs under the `tricky_store` module slot (it's a TrickyStore-lineage replacement, uses `/data/adb/tricky_store/` keybox+target, NOT Specter's `teesim` id which is JingMatrix's). `ksud module disable tricky_store` then installing re-populated that slot. SHA256 `4cde854bdc6add7a3f587dae24d3cefff519206716b2d0dea7ff4c2772bb86ef`.
- TEESimulator-RS confirmed **actively serving** (logcat `TEESimulator: Found generated response...`, `Generating software key...`), not just forwarding to HAL. Keybox TAKR 64 confirmed healthy by Specter.
- **Found + fixed a fingerprint bug:** Specter's auto-pipeline set `/data/adb/pif.prop` to **Pixel 11 Pro XL, DEVICE_INITIAL_SDK_INT=37** (RKP trigger) while the module's `pif.prop` had tangorpro SDK 33 — two conflicting files. Set BOTH to Pixel Tablet / tangorpro **SDK 33** (under RKP threshold). The KOWX712 fork reads `/data/adb/pif.prop` as an override, so keep both in sync.
- **RELIABLE verdict tool: `com.henrikherzig.playintegritychecker` (SPIC/Herzig).** Set Nonce=local, Verdict=local for self-contained decode (no backend). Controls (1440-wide): nonce local ~(398,672), verdict local ~(291,903), Make request ~(761,1098). The OTHER checker (`gr.nikolasspyr`) is UNRELIABLE — it showed "Fail" on a run that fired NO integrity request at all; don't trust it.
- **DEFINITIVE RESULT (SPIC local decode): Device recognition verdict = `NO_INTEGRITY`.** Meets no level. Since Basic integrity does NOT use the keybox, the failure is **DroidGuard judging the device as tampered**, not an attestation/keybox problem.
- **Post-reboot: device must be UNLOCKED before checks** (keystore super keys are biometric-encrypted; locked state misbehaves). User asked to pause for manual unlock after every reboot.

### Where this leaves things (important for next agent)

- Three attestation architectures now ALL give NO_INTEGRITY: osm0sis PIF v19, KOWX712 inject fork (multiple fingerprints), and TEESimulator-RS + keybox + SDK33. The PIF module and fingerprint are NOT the variable.
- **Basic failing = DroidGuard detects the modified device.** Basic was previously PASSING with AlwaysStrong (score 60) on this exact device/kernel, so it's achievable — the regression is from the modular stack, not fundamental kernel detection.
- **Leading theory:** the many modules + resets today, OR a DroidGuard snapshot/account soft-penalty from repeated failed attempts, OR the modular stack has a conflict AlwaysStrong avoided. Also possible: repeated manipulation today put the account/device in a temporary NO_INTEGRITY penalty state (needs multi-hour cooldown).
- **Recommended next: roll back to AlwaysStrong** (the only config empirically proven to get Basic on this device). It bundles TEESimulator-RS + a patched PIF as one integrated module, avoiding inter-module conflicts. Then give it a cooldown before judging. Device/Strong remains a separate, harder problem (needs a valid unrevoked keybox + reliable TEE sim).

### CORRECTION + ROOT CAUSE 2026-12-14 ~09:10 (Opus 5.5 review + SUSFS verification)

> **SUPERSEDED for Basic.** The SUSFS facts hold, and they still explain what native root detectors see (Duck Detector audit below). The claim that Basic fails because root is visible does **not** hold: Basic passes with su visible (13:02, and Attempt 2 step 2).

An Opus 5.5 subagent reviewed the above and caught that the analysis chased attestation/TEE/PIF while under-weighting **root visibility**. On-device checks then confirmed the real root cause.

**Corrections to earlier blocks:**

1. **08:50 error (now struck through):** "DroidGuard rejects software attestation even for Basic" is FALSE. Basic (MEETS_BASIC_INTEGRITY) is DroidGuard's runtime/software assessment and does NOT consume the keybox or hardware attestation. `teeBroken`, software attestation, keybox revocation, and RKP/DEVICE_INITIAL_SDK_INT ALL only affect DEVICE/STRONG, never Basic.
2. **TEESimulator mis-attribution:** AlwaysStrong did not pass Basic "because of TEESimulator-RS" — TEE sim doesn't help Basic. It passed because it hid root adequately and/or its PIF injected at the time.
3. **SDK threshold imprecision (DEVICE-only):** SDK 33 is not clearly "under" the RKP line; the safer non-RKP profile is SDK ≤ 32 (the earlier Pixel 6a/bluejay profile). Moot for Basic.
4. **"Keybox confirmed not revoked":** only as current as Specter's cached revocation list (stale per Phase 1 §2). Moot for Basic.
5. **PIF v19 DEX "dead on A17":** real and compounding, but NOT the Basic blocker — even perfect Build spoofing won't pass Basic if root is visible.

**ACTUAL ROOT CAUSE — root is visible to DroidGuard:**

- DroidGuard runs inside the GMS process. GMS is deliberately OFF the NeoZygisk denylist (so PIF can inject). With GMS not denylisted, NeoZygisk does NOT unmount KSU modules/overlays from it — so root hiding in GMS depends entirely on **SUSFS masking artifacts at the kernel VFS layer**.
- **SUSFS is INSTALLED BUT INACTIVE.** Verified on-device: `/data/adb/susfs4ksu` dir + `/data/adb/ksu/bin/susfsd` binary exist, BUT `susfsd` is NOT running, there is NO `/sys/kernel/susfs`, NO `ksu_susfs` binary, and the kernel `6.6.144-4k-g01ee97578159` has no SUSFS marker. The kernel is **not SUSFS-patched**, so the SUSFS module is inert → no kernel-level root hiding.
- Result: DroidGuard sees KSU-Next artifacts (overlayfs mounts, `/data/adb`, `su`, namespace anomalies) inside non-denylisted GMS → `NO_INTEGRITY` on root detection alone. This explains why all three attestation architectures failed identically — none changed root visibility.

**REAL FIX PATH (high ROI): flash a SUSFS-patched kernel** for OnePlus 13 dodge / LineageOS A17 so susfs4ksu + susfsd become functional and can hide root from GMS. NeoZygisk DenyList + HMA-OSS only cover package visibility / denylisted processes, not GMS. Rolling back to AlwaysStrong may NOT work now, because the likely cause is missing kernel hiding + possibly tightened server-side detection, not the modular stack per se.
**Next diagnostic before/after any kernel change:** install a root-detector that reflects DroidGuard's view (Momo / Native Detector) and confirm whether `su`, `/data/adb`, overlay mounts are reachable from a normal (non-root) process. One reboot + one check per change; stop spamming CHECK (429 + post-`pm clear` re-enrollment churn corrupt the signal).
**Caveat to verify:** was Basic passing with AlwaysStrong on THIS same non-SUSFS kernel? If yes, SUSFS absence isn't the whole story (could be a LineageOS kernel update that dropped SUSFS, or server-side tightening). Check kernel history.

### UPDATE 2026-12-14 ~09:35 — SUSFS loaded but STILL NO_INTEGRITY; two blockers identified

> **SUPERSEDED.** "The guard LKM cannot register `sus_path`" still holds. "Two blockers, either of which forces NO_INTEGRITY" does not: the NO_INTEGRITY readings came from SPIC.

Acted on the SUSFS finding + a second Opus 5.5 review (on-device). Results:

- **Loaded the guard LKM:** `ksud susfs load --kmi android15-6.6` (auto-detect fails; only android15-6.6 guard LKM is bundled in ksud 3.4.2 — android16/17 assets missing). `ksud susfs autoload enable --kmi android15-6.6` set. After reboot: `ksud susfs support` = Supported, guard LKM auto-loads at post-fs-data.
- **Guard LKM is genuinely functional** (not a no-op): dmesg shows `susfs_guard_lkm v2.3.0-gki` bootstrapping via kprobe, resolving kernel symbols at runtime (kallsyms), inserting live LSM hooks (inode_getattr/permission/unlink/rename/setattr/etc.). Runtime symbol resolution makes it **KMI-label-independent** — the android15-vs-android17 mismatch is cosmetic, NOT the problem.
- **Cleared the stale DroidGuard cache** (`rm -rf /data/data/com.google.android.gms/app_dg_cache`, succeeded this time) + reboot. Still NO_INTEGRITY. So stale cache was not the cause.
- **STILL `NO_INTEGRITY`** (SPIC local decode, verified, device unlocked). Loading SUSFS was necessary-but-insufficient.

**TWO independent blockers, either of which forces NO_INTEGRITY:**

1. **Root still visible — SUSFS loaded but NO sus_paths registered.** The guard LKM applies built-in defaults only; the live driver is KSU-Next `susfsd` (config at `/data/adb/ksu/module_configs/internal.ksud.susfsd/persist.config`, which holds ONLY `autoload.*` — no sus_path/sus_mount list). The `/data/adb/susfs4ksu/*.txt` files are INERT (old standalone susfs4ksu module, NOT installed; sus_path.txt/sus_mount.txt are comment-only templates). Concrete leak: **`/system/bin/su`** (7,059,584 bytes = identical to `/data/adb/ksud`, world-executable `rwxr-xr-x`) is unhidden — a classic root signal. `/proc/susfs_path` hide-counters all 0 (nothing user-registered). Mount surface is tiny (modules are mostly Zygisk/no-mount), so sus_MOUNT is low-value; **sus_PATH (su, /data/adb, /data/adb/ksu, /data/adb/modules) is the fix**.
2. **Build-spoof not reaching DroidGuard — PIF injection unverified/likely broken.** Checked GMS main (no PIF lib in /proc/<pid>/maps, TracerPid=0) and logcat: ZERO PIF/Java/spoof/inject entries even with the KOWX712 fork's `DEBUG=true`. System `ro.build.fingerprint` still real OnePlus. If DroidGuard still sees model CPH2655, NO_INTEGRITY persists regardless of root hiding. SUSFS does nothing for Build spoof.

**sus_su:** `sus_su=-1` (disabled), `sus_su_active=2` (modern manifest/allowlist mode). Irrelevant to DroidGuard (it checks su _files_/mounts, not the su transition). Don't prioritize.

**Next steps (Opus 5.5 ordered):** 0. **DIAGNOSE FIRST: install a native root detector** (Momo by vvb2060 / Native Detector) to separate the two failure modes. Prediction: it flags `/system/bin/su`. If it's clean but DroidGuard still NO_INTEGRITY → the blocker is Build-spoof/server, not root.

1. **Register real sus_paths** via KSU-Next Manager's SUSFS settings / susfsd config (NOT the inert `/data/adb/susfs4ksu` dir): `/system/bin/su`, `/data/adb`, `/data/adb/ksu`, `/data/adb/modules`. Prefer sus_path (hide-in-place) over `try_umount` for GMS to preserve PIF's zygisk injection. **CAVEAT: the KSU-Next guard LKM is a lightweight self-protector; it may not support arbitrary sus_path registration without the FULL susfs kernel patch. If so, a SUSFS-patched kernel is required for proper hiding.**
2. **Verify Build spoof reaches DroidGuard:** fire one check and while `com.google.android.gms.unstable` is alive, inspect `/proc/$(pidof com.google.android.gms.unstable)/maps` for the PIF lib + logcat for PIF spoof entries. If model still CPH2655, fix PIF injection first.
3. Gentle cache refresh (force-stop GMS, delete app_dg_cache + app_dgp; SELinux: ksu context lacks allow-rule to privapp_data_file MLS cats — use a more privileged su domain or momentary setenforce 0), reboot, ONE SPIC check (respect 429 cooldown).

**Realistic assessment:** Basic needs BOTH root hidden AND Build spoofed into DroidGuard. Current stack achieves neither on A17. Likely requires a **SUSFS-patched kernel** (proper hiding) + a **working PIF injection**, OR rolling back to **AlwaysStrong** (worked before — possibly on a different kernel/GMS version; verify kernel history).

### UPDATE 2026-12-14 ~09:55 — SUSFS-patched KERNEL path RULED OUT (not feasible/safe); boot backup secured

Investigated flashing a full SUSFS kernel (Opus 5.5 subagent, on-device + repo docs). **Verdict: do NOT flash a SUSFS kernel. No safe candidate exists.**

- **Kernel is in `boot.img` (GKI 2.0).** Live `boot_b` = /dev/block/sde48, 100,663,296 bytes (96 MiB), page size **4096 (4k)**, `CONFIG_ARM64_4K_PAGES=y`, `CONFIG_MODVERSIONS=y`. Running kernel has **NO `CONFIG_KSU` / `CONFIG_KSU_SUSFS`** compiled in. Root is KSU-Next as an **LKM patched into `init_boot.img`** (KMI android15-6.6), NOT built into the kernel; SUSFS is only the runtime guard LKM. (Confirmed: `docs/update-flow.md` §6, `update-lineageos` SKILL.md — every update re-patches init_boot; kernel is stock LineageOS GKI, never rebuilt.)
- **No compatible prebuilt SUSFS boot image exists** for LineageOS dodge / A17 / 6.6.144. Only generic `android15-6.6` GKI KSU+SUSFS kernels exist, and dropping one here = concrete BRICK RISK: `MODVERSIONS=y` CRC-checks `vendor_dlkm` modules → generic kernel → no modem/WiFi/display → bootloop; missing device-specific kernel bits; must be 4k (not 16k); and would collide with the existing KSU-Next LKM in init_boot (two KSU impls).
- **No kernel-build pipeline in repo** (`scripts/` has only `update-lineage.ps1`); building from source is out of scope. The **Dodge Toolbox command box is hard-restricted to `fastboot flash recovery|init_boot` and REFUSES `fastboot flash boot`.** So replacing the kernel is outside every tested path.
- **Boot backup secured (read-only, verified):** `x-drive\boot_b-backup-dodge-6.6.144-2026-12-14.img`, 100,663,296 bytes, SHA-256 `6b0ffb59cb9741f4ffc50d9354092b6a3bdf7484c0701d3a90d5f477eee5ac5b` (matches device end-to-end). Rollback if ever needed (bootloader): `fastboot flash boot "x-drive\boot_b-backup-dodge-6.6.144-2026-12-14.img"` or restore via OrangeFox. (Device-side temp copy `/data/local/tmp/boot_b_backup.img` 96 MiB — safe to delete.)

**PIVOT — reversible, zero-brick-risk next steps (do these INSTEAD of a kernel flash):**

1. **Verify PIF actually spoofs Build into DroidGuard** — the likely DECISIVE blocker. Fire one check; while `com.google.android.gms.unstable` is ALIVE, inspect `/proc/<pid>/maps` for the PIF lib + logcat for PIF "spoofing" entries. If DroidGuard still sees CPH2655, fix PIF injection — SUSFS/kernel is moot until then. (SPIC still shows model CPH2655 = Build NOT spoofed.)
2. **Test whether the EXISTING guard LKM can register sus_paths without a new kernel** — via KSU-Next Manager SUSFS settings / `susfsd` config / writing `/proc/susfs_path`. The guard LKM already inserted getattr/perm/unlink hooks and reports `hide_from_apps=1`, so it may do more than self-protect. Zero brick risk, fully reversible. Target: hide `/system/bin/su`, `/data/adb`.
3. Native root detector (Momo/Native Detector — note Momo is Telegram-only/unverifiable; prefer GitHub-sourced Securify) to confirm the real detected signal.
4. Kernel flash ONLY as last resort, and ONLY from a reputable dodge maintainer's SUSFS GKI build verified against this LineageOS build — never an improvised generic image.

### UPDATE 2026-12-14 ~09:50 — BOTH reversible tests done; diagnosis OVERTURNED

> **PARTLY SUPERSEDED.** "PIF Build-spoof works, and root hiding is not the limit" still holds. "Basic fails because DroidGuard sees `/system/bin/su`" does not: see the `su_compat` note in the Attempt 2 keybox audit, and 13:02.

Ran the two reversible tests. Result flips the earlier "PIF is the decisive blocker" assumption.

**TEST 1 — PIF Build-spoof actually WORKS (was a stale-process artifact, NOT broken).**

- `com.google.android.gms.unstable` (DroidGuard) is a LONG-LIVED process. The instance running through all prior checks (PID 11794) had NO PIF injection in `/proc/<pid>/maps` and produced ZERO PIF logcat lines — because it had forked at boot BEFORE PIF/zygisk were ready, and never re-forked.
- Killed it (`kill -9` the unstable pid; reversible, auto-restarts) → forced a FRESH fork (PID 28427). The fresh process shows PIF injecting correctly: `PIF: Set 'MODEL' to 'Pixel Tablet'`, MANUFACTURER=Google, BRAND=google, DEVICE=tangorpro, PRODUCT=tangorpro_beta, SECURITY_PATCH=2026-11-05. (`[INJECT] Dex payload skipped because spoofProvider and spoofSignature are false` = keystore/signature spoof for STRONG only, irrelevant to Basic.)
- The integrity token fired AFTER the fresh fork (requestIntegrityToken finished 09:48:07, PIF injected 09:48:02) → **STILL NO_INTEGRITY.** So Build-spoof reaching DroidGuard does NOT fix it. PIF/Build is NOT the blocker.
- IMPLICATION: on boot, gms.unstable can start before PIF is ready → stale process with no spoof. Even a correctly-spoofed fresh DroidGuard still fails, so this is moot for Basic — but note it for STRONG/DEVICE work later.

**TEST 2 — root hiding is THE blocker, and the guard LKM CANNOT do it.**

- `ksud susfs` subcommands are only: load/unload/autoload/support/version/variant/features. **No add-sus-path / sus-mount command exists.**
- `/proc/susfs_*` nodes are world-writable but REJECT all path-registration writes (tried `/system/bin/su`, `add …`, `hide …`, `path …` → every write rc=1/FAILED). The guard LKM only self-protects its own `/proc/susfs_*` nodes ("[ours: clear/del refuse it]"); it does NOT register arbitrary sus_paths.
- `/system/bin/su` (7 MB, world-exec) STAYS visible to a non-root (uid 2000) process after all attempts.
- CONCLUSION: full SUSFS path-hiding (sus_path for `/system/bin/su`, `/data/adb`) requires the kernel-patched `CONFIG_KSU_SUSFS` — i.e. the SUSFS-kernel flash that is RULED OUT. The lightweight guard LKM is a self-protector only; it cannot hide KSU's su binary.

**NET DIAGNOSIS:** Basic fails because DroidGuard sees `/system/bin/su` (+ KSU artifacts). PIF/Build spoof works but is irrelevant while root is visible. On THIS kernel the modular stack has NO way to hide `/system/bin/su` (no SUSFS kernel, guard LKM can't register paths). This is why the module swap away from AlwaysStrong regressed Basic from 60→0.

**TWO REAL OPTIONS (both avoid the ruled-out kernel flash):**

- **A) Roll back to AlwaysStrong** — integrated module that PASSED Basic on this exact device/kernel before (score 60). It hides root via a mechanism that works without a SUSFS kernel (likely Zygisk DenyList-style kernel_umount of KSU mounts from GMS, while its own PIF still injects). PROVEN here. Pragmatic.
- **B) Reversible experiment on current stack: add GMS to the NeoZygisk DenyList (umount/enforce), re-fork gms.unstable, re-check.** If `/system/bin/su` is a KSU bind-mount, denylist umount removes it from GMS's view (hiding root) while the already-loaded PIF zygisk .so keeps spoofing Build. Zero brick risk, fully reversible. If it passes → fix without rollback; if PIF breaks under umount → confirms the conflict and points back to A. NOTE: currently GMS is deliberately OFF the denylist precisely so PIF can inject — this tests whether both can coexist via NeoZygisk's inject-then-umount ordering.
- First also worth checking: WHY does `/system/bin/su` exist at all (clean KSU-Next doesn't put su in /system/bin). If it's a removable mount/module artifact, unmounting/removing it (or KSU's "su in /system" setting) could hide it directly.

### UPDATE 2026-12-14 ~10:05 — Option B (DenyList umount) is a DEAD END; root signal is a kernel phantom

> **PARTLY SUPERSEDED.** The phantom-node and mount-namespace findings hold. "The current modular stack cannot pass Basic on this kernel" does not: it passes, with the keybox (Attempt 2 step 2).

Investigated before changing anything; B cannot work on this kernel:

- **`/system/bin/su` is a KERNEL-SYNTHESIZED phantom node, not a file or mount.** `stat` reports size 7,059,584 but `cat`/`head` read **0 bytes** (unreadable); it is NOT in `/proc/mounts` or mountinfo. KSU-Next's kernel driver synthesizes it. A DenyList/umount removes module OVERLAY mounts — there is no mount here to remove, so umount cannot hide it.
- **GMS already has `umount_modules: true`** — its KSU App Profile (`ksud profile get com.google.android.gms`) shows `non_root: { use_default: true, umount_modules: true }`. So "add GMS to the denylist/umount" is ALREADY the device's state. (NeoZygisk `denylist_enforce=2`.)
- **PROOF umount doesn't help:** `nsenter -t <gms.unstable pid> -m -- ls -la /system/bin/su` (entering DroidGuard's OWN mount namespace) → `/system/bin/su` is STILL fully visible. DroidGuard sees the phantom su despite umount being active.
- KSU-Next `sus_su_active=2` (kernel inline-hook mode) hides the su TRANSITION (the prctl), NOT the su FILE node. No runtime lever (`ksud`, `/proc/susfs_*`) hides the file node without kernel SUSFS.

**EXHAUSTED all reversible modular levers:** PIF Build-spoof WORKS (fresh fork) · guard-LKM sus_path IMPOSSIBLE · DenyList umount ALREADY ON and can't hide the kernel phantom su · SUSFS kernel RULED OUT (brick risk). The current modular stack cannot pass Basic on this kernel.

**→ RECOMMENDATION: roll back to AlwaysStrong** (the integrated config that passed Basic = score 60 on this exact device/kernel before the module swap). Rollback = remove the current modular stack (KOWX712 PlayIntegrityFix [INJECT], TEESimulator-RS) and reinstall the AlwaysStrong module. Module-management only (`ksud module install/uninstall`), reversible, no flash.

- OPEN QUESTION for the handoff: how did AlwaysStrong pass Basic on this SAME kernel if the kernel-phantom `/system/bin/su` is unhideable without SUSFS? Either (a) AlwaysStrong's approach doesn't depend on hiding the su file node (achieves Basic another way), or (b) the su-node exposure / a KSU-Next behavior changed around the same time as the module swap, or (c) su-node visibility is NOT actually the DroidGuard signal and the real cause is elsewhere (unproven — a native detector like Momo/Securify would confirm). Verify empirically after the AlwaysStrong rollback: if it passes, su-visibility was a red herring or AlwaysStrong hides it; if it still fails, the kernel itself is the blocker.

### UPDATE 2026-12-14 ~10:05 — AlwaysStrong ROLLBACK DONE; STILL NO_INTEGRITY → cause is ENVIRONMENTAL (kernel/ROM/server), not the module

> **SUPERSEDED.** The NO_INTEGRITY verdicts here were SPIC false negatives. AlwaysStrong passed Basic, and so did the modular stack. The "environmental cause" conclusion is wrong; see 13:02 and Attempt 2.

Installed AlwaysStrong v1.0.5 (`id=tricky_store`, authors Evokerr/JingMatrix/Enginex0/osm0sis/KOWX712 — integrated TEESimulator-RS + PlayIntegrityFork). Its customize.sh auto-removed 3 conflicts (KOWX712 playintegrityfix, TEESimulator-RS, specter). Rebooted → AlwaysStrong active, aswatcher daemon running. Ran `action.sh`: keybox OK, fetched fresh fingerprint **Google Pixel 6a / bluejay** (patch 2026-11-05), `pif_native_fetch: installed STRONG Pixel 6 fingerprint (fork) google/bluejay_beta/...`. Killed gms.unstable for a fresh fork, fired SPIC → **STILL NO_INTEGRITY** (device verdict empty, accounts healthy, no BAD_AUTHENTICATION).

**DECISIVE CONCLUSION — it is NOT the module.** Four distinct stacks (osm0sis PIF v19, KOWX712 inject, TEESimulator-RS, and the proven AlwaysStrong) ALL yield identical NO_INTEGRITY. The invariant is the DEVICE/KERNEL/ENVIRONMENT.

- Build: LineageOS **24.0, built Dec 8 2026**, kernel **6.6.144-4k** (compiled Dec 8), security patch 2026-11-05. Weekly nightlies in `artifacts/builds/`: 20261208 (current) ← 1201 ← 1124 ← 1117 ← 1110 ← 1103. User updates weekly via this repo's updater.
- NO LineageOS build here has SUSFS (`CONFIG_KSU_SUSFS`) — the kernel is stock, re-patched only with the KSU-Next LKM in init_boot each update. So root (`/system/bin/su` kernel phantom) was NEVER SUSFS-hideable on any of these builds.
- Therefore AlwaysStrong's prior "score 60" was EITHER (a) not actually dependent on hiding su (su-visibility is NOT the Basic signal — the subagent's prediction is unconfirmed; we never ran a native detector), OR (b) before a recent change: a **DroidGuard/Basic server-side tightening**, or something the **Dec 8 LineageOS build** introduced (su exposure / SELinux / signal), that broke a previously-passing setup.
- CAUTION: many integrity checks were fired today → **HTTP 429 rate-limiting can return false NO_INTEGRITY**. Some of today's failures may be throttle artifacts, not true verdicts. STOP firing checks; let it cool down (hours).

**DEVICE LEFT ON AlwaysStrong** (the known-good baseline — best resting config; modular stack removed).

**NEXT STEPS (non-thrashing; module-swapping is exhausted):**

1. STOP hammering the SPIC checker. Wait for the rate-limit to cool (several hours), then test ONCE — ideally with the REAL app the user needs (e.g. Google Wallet / their banking app), not the checker, which is more meaningful and less throttled.
2. If it still fails cold: the cause is the Dec 8 LineageOS kernel/ROM or a Google-side Basic tightening. Check community reports for dodge/LineageOS-24 Play-Integrity breakage around early Dec 2026.
3. Only real root-hiding fix remaining = a SUSFS-patched dodge kernel from a reputable maintainer verified against this LineageOS build (none exists yet; DO NOT improvise — see the kernel-flash ruling above). Boot backup is saved at `x-drive\boot_b-backup-dodge-6.6.144-2026-12-14.img`.
4. Compare against the last build where integrity worked (if the user recalls which nightly): the repo keeps prior `artifacts/builds/`; diffing kernel/SELinux between that and 20261208 could pinpoint a local regression. Rolling the kernel back is brick-risk (same ruling).

## Installed Modules

> **State as of ~09:00 on 14 Dec, not current.** The live stack is in the Current Status block and at the end of this doc.

| Module                  | Version                  | Status       |
| ----------------------- | ------------------------ | ------------ |
| NeoZygisk               | v2.4 (289-08080ef-debug) | Enabled      |
| TrickyStore-OSS         | v3.1.0 (172-41383f5)     | Enabled      |
| PlayIntegrityFork (PIF) | v19                      | **Disabled** |
| Specter                 | v2.0.0                   | Enabled      |
| HMA-OSS Zygisk          | oss-179                  | Enabled      |
| Vector (LSPosed fork)   | v2.2 (3080)              | Enabled      |
| VBMeta Disguiser        | v1.4.0                   | Enabled      |
| Encore Tweaks           | 5.2.2                    | Enabled      |

**Not installed (blocked by KSU security rule):** TrickyStore Addon Enhanced v5.53.1

## Configuration

- **Keybox**: TAKR 64 from Specter pool (fetched from keybox.kowx712.cc), reported "not revoked"
  - Warning during fetch: "Missing RSA key block" — EC-only, no RSA keys
  - RSA certgen error in logs: `"RSA key size must be 2048, 3072, or 4096; got 1024"`
- **Fingerprint (PIF custom.pif.prop)**: Pixel 9 Pro / caiman_beta / DEVICE_INITIAL_SDK_INT=34 (changed from cubs→caiman via autopif4.sh)
- **Fingerprint (TrickyStore pif.prop)**: Pixel 6a / bluejay / SDK 32 — **MISMATCHED with PIF config**
- **PIF settings**: spoofBuild=1, spoofProps=1, spoofProvider=0, spoofSignature=0, verboseLogs=100
- **target.txt**: ~400+ apps; `!` removed from GMS/GSF/Vending entries (software attestation mode)
- **TrickyStore-OSS daemon**: running, intercepting KeyMint calls
- **TrickyStore TEE status**: `teeBroken=true` — hardware TEE inaccessible, falls back to software attestation

## Diagnostic Findings

> **State as of ~09:00 on 14 Dec, not current.** Some findings below were later explained: `/system/bin/su` comes from KSU-Next `su_compat` and is visible only to root-granted uids, and `teeBroken` is likely the ID-attestation mismatch (CPH2653 vs CPH2655).

### What's working

- NeoZygisk: running, DenyList active, loading 2 modules into processes
- TrickyStore-OSS: daemon running, intercepting `integrity.api.key.alias` keypair generation
- PIF v19 Native side: property hooks active (ro.secure, ro.debuggable, etc.)
- Boot properties spoofed: `ro.boot.verifiedbootstate=green`, `ro.secure=1`
- VBMeta Disguiser: `ro.boot.vbmeta.device_state=locked`
- GMS is NOT on NeoZygisk denylist (correct per guide)
- Specter: successfully fetched keybox TAKR 64, confirmed not revoked
- PlayIntegrity token IS received by SPIC (server-side evaluation happens)

### What's NOT working

- **PIF Java/DEX side never loads into GMS** — zero `PIF/Java` log entries even with verboseLogs=100
  - Build fields never spoofed: SPIC shows real model CPH2655
  - Likely cause: PIF v19 DEX injection incompatible with Android 17 / API 37
- **Hardware TEE is broken** (`teeBroken=true`) — TrickyStore can only do software attestation
- **TAKR 64 keybox is EC-only** — RSA attestation flows fail
- **Fingerprint mismatch** between TrickyStore pif.prop (Pixel 6a SDK 32) and PIF custom.pif.prop (Pixel 9 Pro SDK 34)
- TrickyStore Addon Enhanced not installed (KSU security rule blocked it)
- ALL integrity levels fail (score 0) — regression from AlwaysStrong

## Troubleshooting Steps Taken

### Phase 1: AlwaysStrong diagnostics (before swap)

#### 1. Initial diagnostics

- Confirmed KernelSU root access working (had to grant Shell superuser in KSU manager first)
- Listed all modules via `ksud module list`
- Checked fingerprint exists in `/data/adb/modules/tricky_store/custom.pif.prop`
- Reviewed logcat for PIF/TEESimulator/Zygisk entries
- Confirmed GMS not on denylist

#### 2. Checked keybox

- Keybox exists at `/data/adb/tricky_store/keybox.xml` (4.6KB)
- AlwaysStrong WebUI shows 3 green checkmarks for evokerrkey66
- Local revocation check passes — but local check uses stale/cached revocation list

#### 3. Enabled VBMeta Disguiser

- `ro.boot.vbmeta.device_state` was empty → now "locked"
- **Result: No change** — device integrity still fails

#### 4. Force-stopped GMS

- Ran `am force-stop com.google.android.gms`
- `pm clear com.google.android.gms.unstable` failed (package not clearable)

#### 5. Deleted keybox to force re-fetch

- Deleted `/data/adb/tricky_store/keybox.xml` → rebooted
- AlwaysStrong re-fetched the same evokerrkey66 (only 1 key in pool)
- **Conclusion**: evokerrkey66 is almost certainly revoked server-side by Google

### Phase 2: Module swap to TrickyStore-OSS + PIF + Specter

#### 6. Removed AlwaysStrong

- `ksud module uninstall tricky_store` → rebooted
- Confirmed AlwaysStrong removed from module list

#### 7. Downloaded replacement modules

- TrickyStore-OSS v3.1.0 (1.23 MB)
- TrickyStore Addon Enhanced v5.53.1 (10.82 MB)
- PlayIntegrityFork v19 (0.33 MB)
- Specter v2.0.0 (0.57 MB)

#### 8. Installed modules

- Pushed zips to `/data/local/tmp/` (not `/sdcard/` — storage not reliably mounted)
- Installed TrickyStore-OSS → rebooted
  - Install log: added AOSP software keybox by default
- Installed PIF v19 → success
- TrickyStore Addon Enhanced → **BLOCKED** by KSU security rule ("Possible bootloop | Break other modules | Signs of ai-generated code"), volume-down confirmation timed out
- Specter v2.0.0 → installed (user pressed volume-down in time)

#### 9. Ran Specter Action pipeline

- Play Store force-stopped
- Auto-targeting enabled, skipped target generation
- Fetched keybox: TAKR 64 (entry 1 of 1)
- Warning: Missing RSA key block
- Checked Google revocation: **not revoked**
- Keybox installed successfully
- Detected PIF, started fingerprint update → Pixel 10 Pro blazer_beta

#### 10. Tested with SPIC

- **Result: Score 0** — all integrity levels fail
- Regression from score 60 (basic was passing with AlwaysStrong)

### Phase 3: Systematic troubleshooting (all failed — score stayed 0)

> **SUPERSEDED readings.** Every "score 0" here came from SPIC (classic API) or the kblack composite, not from a standard-API verdict. Do not read them as Basic failing.

#### 11. Cleared GMS cache + DroidGuard cache + killpi.sh

- `pm clear com.google.android.gms`
- `rm -rf /data/data/com.google.android.gms/app_dg_cache/`
- Ran `/data/adb/modules/playintegrityfix/killpi.sh`
- **Result: Still score 0**

#### 12. Removed `!` from target.txt

- Removed `!` suffix from `com.google.android.gms`, `com.google.android.gsf`, `com.android.vending`
- Switched from hardware to software attestation mode
- **Result: Still score 0**

#### 13. Disabled Specter (triple-stack conflict)

- Identified from Reddit guide: Specter is a REPLACEMENT for TrickyStore+PIF, not a supplement
- Running all three causes conflicts
- Disabled Specter via `ksud module disable specter`
- Full `pm clear com.google.android.gms` + reboot
- **Result: Still score 0**

#### 14. NeoZygisk toggle

- Disabled NeoZygisk → reboot → enabled NeoZygisk → reboot
- Attempted to reset Zygisk injection state
- **Result: Still score 0**

#### 15. Changed fingerprint to Pixel 9 Pro (API 34)

- Ran `autopif4.sh -a` to get oldest available device fingerprint
- Changed from Pixel 11 (cubs, SDK 37) → Pixel 9 Pro (caiman, SDK 34)
- Rationale: DEVICE_INITIAL_SDK_INT < 36 avoids RKP requirement
- **Result: Still score 0**

#### 16. Enabled PIF verbose logging

- Changed `verboseLogs=0` → `verboseLogs=100` in custom.pif.prop
- **Finding**: Only `PIF/Native` entries appear (property hooks). Zero `PIF/Java` entries.
- PIF's DEX/Java side is NOT loading into GMS — Build fields never spoofed
- SPIC still shows Model: CPH2655 (real device)

#### 17. Tested PIF alone (TrickyStore disabled)

- Disabled TrickyStore-OSS via `ksud module disable tricky_store`
- Specter already disabled
- Only PIF + NeoZygisk + supporting modules active
- **Result: Still score 0** — confirms PIF v19 DEX injection broken on Android 17

#### 18. User changes: re-enabled TrickyStore + Specter, disabled PIF

- TrickyStore-OSS: re-enabled
- Specter: re-enabled
- PIF: disabled
- HMA-OSS: updated to oss-179
- **Result: Still score 0**

## Root Cause Analysis (from Opus 5.5 subagent analysis)

> **SUPERSEDED in full — history only.** PIF DEX, the TEE and the keybox format are not what blocked Basic. The measured causes are the keybox (Basic) and the keybox provenance (Device); see 13:02, 13:10 and Attempt 2.

### Primary cause: PIF v19 DEX injection broken on Android 17

- PIF's Native side loads fine (property hooks work)
- PIF's Java/DEX side NEVER injects into GMS process
- Without DEX injection, Build field spoofing doesn't happen
- GMS sees real CPH2655 device → Google server rejects attestation
- Android 17 (API 37) likely changed classloader isolation or SELinux policy that PIF v19 doesn't handle
- **AlwaysStrong's bundled PIF used a different/patched implementation** that handled the newer injection path — that's why it worked

### Secondary cause: Hardware TEE broken

- `teeBroken=true` in TrickyStore's status file
- TrickyStore-OSS can only do software attestation (confirmed: `createOperation: serving software operation`)
- AlwaysStrong bypassed this with TEESimulator-RS which _simulated_ a working TEE
- Without TEE simulation, even if Build spoofing worked, only Basic would pass (not Device/Strong)

### Tertiary cause: Malformed keybox

- TAKR 64 keybox is EC-only (no RSA key block)
- RSA certgen errors: `"RSA key size must be 2048, 3072, or 4096; got 1024"`
- Some attestation flows require RSA and fail

### Contributing: Fingerprint config mismatch

- TrickyStore `pif.prop`: Pixel 6a (bluejay), SDK 32
- PIF `custom.pif.prop`: Pixel 9 Pro (caiman), SDK 34
- If both were active, cert chain and Build fields would point to different devices

## Options for Next Steps

> **SUPERSEDED.** Paths A and C were tried, and the "score 60 proven" claim was a misread. The only remaining lever for Device is a keybox Google honours; see the bottom of this doc.

### Path A: Fix current stack (smallest change)

- [ ] Re-enable PIF v19
- [ ] Sync PIF's `custom.pif.prop` to match TrickyStore's `pif.prop` (Pixel 6a bluejay, SDK 32)
- [ ] `pm clear com.google.android.gms` + delete DroidGuard cache + reboot
- [ ] Test — if PIF DEX still doesn't load, this path is dead

### Path B: Roll back to AlwaysStrong (proven for Basic)

- [ ] Disable TrickyStore-OSS + Specter + PIF
- [ ] Reinstall AlwaysStrong v1.0.5 (TEESimulator-RS + bundled PIF)
- [ ] Delete old evokerrkey66 keybox before boot to force fresh fetch
- [ ] Gets Basic back (score 60), then work on Device/Strong separately
- Risk: evokerrkey66 may be re-fetched (only 1 in pool)

### Path C: TEESimulator-RS standalone + PIF (modular fix)

- [ ] Install TEESimulator-RS standalone to fix `teeBroken=true`
- [ ] Keep PIF v19 for Build spoofing (if DEX injection can be fixed)
- [ ] Use Specter for keybox management
- [ ] Addresses broken TEE while keeping modular approach

### For Device/Strong integrity (all paths)

- Need a complete, unrevoked keybox with RSA key block (not TAKR 64)
- Options: wait for Specter fix, source keybox manually, or try newer TrickyStore-OSS
- Consider IsolPolicy module for isolated process SELinux contexts on Android 17

## UPDATE 2026-12-14 ~12:55 — The "score 60" is a COMPOSITE, not MEETS_BASIC_INTEGRITY (kblack checker analysis)

> **SUPERSEDED by the 13:02 section below.** The Device Integrity row does list MEETS_BASIC_INTEGRITY; the composite score was never the issue.

A second checker reporting ~60 while SPIC shows NO_INTEGRITY was investigated empirically (device on AlwaysStrong v1.0.5). **Finding: the "60" is a composite "Secure" score, and does NOT by itself mean Basic is passing.** All evidence below is request-free (no fresh integrity check fired; device auto-locked mid-analysis).

### Which app shows ~60

- **`com.kblack.demo_play_integrity_api`** ("Play Integrity Check" by kblack). It was foreground and by far the most-used checker today (22 launches, last used 12:51), vs SPIC (`com.henrikherzig.playintegritychecker`) 8 launches and `gr.nikolasspyr.integritycheck` 2. Other installed checkers (com.byxiaorun.detector, com.reveny.nativecheck, com.eltavine.duckdetector, icu.nullptr.applistdetector) were idle.

### How kblack checks (from its pulled APK `base.apk`, 7.55 MB, static analysis)

- Uses **both** the classic (`IntegrityTokenRequest` / `requestIntegrityToken`) and standard (`StandardIntegrityManager` / `prepareIntegrityToken` / `requestHash`, `cloudProjectNumber`) Play Integrity APIs.
- **Firebase/GCP-backed, ad-supported** consumer app (gmp_app_id `1:683679993739:android:...`, AdMob, Crashlytics, RemoteConfig). Not a self-contained local-decode tool like SPIC.
- Presents a **composite "Secure" score out of 100** (layout id `constraintTextScore`; strings "score", "out of", "percent", "Secure") aggregated across **three separately-shown categories**: **App Integrity**, **App Licensing Verdict**, **Device Integrity** (labels `MEETS_BASIC/DEVICE/STRONG_INTEGRITY`, `LICENSED/UNLICENSED`, `PLAY_RECOGNIZED/UNRECOGNIZED_VERSION`).
- **Persists no verdict to disk** — its `shared_prefs`/`files`/`databases` hold only AdMob/Firebase/analytics (verified). The 60 lives only on screen / in memory, and standard-API tokens (`prepareIntegrityToken`) can be **warm/cached**, so the score may reflect an earlier device state.

### Why "60" is NOT proof that MEETS_BASIC_INTEGRITY passes

- **App Integrity (`PLAY_RECOGNIZED`) and App Licensing (`LICENSED`) pass trivially** for any Play-installed app with a signed-in account — independent of root / device tampering. A composite that counts those two can sit around 60 **even when Device Integrity is empty (`NO_INTEGRITY`)**. So "60" is fully consistent with the device still failing.
- The authoritative device signal is the **`deviceIntegrity` array**. SPIC (classic API + local nonce + **local decode**) reads it directly and reports `NO_INTEGRITY`. On the evidence available, SPIC is the more trustworthy readout of DEVICE recognition, and the kblack "60" most plausibly means **App + Licensing pass while Device = NO_INTEGRITY**.
- Caveat on the historical claim: the "AlwaysStrong = Basic, score 60" note in Path B is the **same kblack composite** and may likewise never have meant `MEETS_BASIC_INTEGRITY`. Re-verify via the Device Integrity row, not the score.

### Not yet 100% settled (one datum decides it)

The single disambiguator is **kblack's Device Integrity row**: does it list `MEETS_BASIC_INTEGRITY`, or is it empty/`NO_INTEGRITY`? That requires the screen **unlocked**. The device auto-locked at 12:54 during this analysis; per the standing rule (and the earlier note that keystore super keys are biometric-encrypted), no screen-read or check was done on the locked device — **paused for user unlock**.

### Ordered plan for the user

1. **Unlock the device** (checks misbehave while locked; keystore super keys are biometric-encrypted).
2. **Open kblack and read the DEVICE INTEGRITY row only** (ignore the composite score):
   - Lists `MEETS_BASIC_INTEGRITY` → **Basic IS passing**; SPIC's `NO_INTEGRITY` is the false negative (SPIC-specific decode, HTTP 429, or a stale SPIC result). Trust the device row and confirm with the real target app.
   - Empty / `NO_INTEGRITY` → **Basic is NOT passing**; the 60 is just App + Licensing. SPIC is correct — continue root-hiding + PIF Build-spoof work.
3. **Respect the 429 budget** (~10 checks fired today): wait 30–60 min, then fire **one** fresh check each in SPIC (classic, local nonce, local decode) and kblack, back-to-back, and compare their Device Integrity rows. Watch logcat for `429`/`IntegrityException`; an empty JSON = throttled, not a real verdict.
4. **Third opinion:** `gr.nikolasspyr.integritycheck` shows the three labels explicitly (no composite score), but the log flagged it as flaky (fired no request on one run) — trust it only when its JSON is populated.
5. **Ground truth is the work app:** after a cooldown, test Microsoft Authenticator / Company Portal sign-in. Checker scores are proxies; the target app is what matters.
6. **Keep in view:** PIF Build-spoof into DroidGuard is reported working this session on a fresh `gms.unstable` fork. If the Device row is still `NO_INTEGRITY` despite that, the remaining blocker is root-hiding (SUSFS `sus_path` registration for `/system/bin/su`, `/data/adb`, etc.) per the earlier SUSFS sections — not the checker choice.

### UPDATE 2026-12-14 ~13:02 — RESOLVED: Basic Integrity IS PASSING (kblack Device row read directly; supersedes the "~12:55 composite" analysis)

Unlocked the device and read kblack ("Play Integrity Check", `com.kblack.demo_play_integrity_api`) **Device Integrity row directly** (screenshot evidence), then tapped **Check** for a fresh result (timestamp advanced 13:01→13:02, no `429`/IntegrityException in logcat):

- **✅ Meets Basic Integrity (GREEN CHECK)**
- ❌ Meets Device Integrity (red X)
- ❌ Meets Strong Integrity (red X)
- App Recognition ✅, App Licensing ✅.

**CORRECTION to the ~12:55 section:** the subagent assumed the composite 60 implied an empty `deviceIntegrity`. The actual Device Integrity row DISPROVES that — `MEETS_BASIC_INTEGRITY` is explicitly PASSING. (The "Model CPH2655" shown is the app's local Build readout, not the token's spoofed value.)

**Reconciliation of the two checkers:**

- **kblack uses the STANDARD Integrity API** (`StandardIntegrityManager`/`prepareIntegrityToken`, warm token) — the CURRENT API that real apps use. It reports **Basic = PASS**.
- **SPIC uses the deprecated CLASSIC Integrity API** (local nonce + local decode). It reported `NO_INTEGRITY` — a **FALSE NEGATIVE**, from classic-API deprecation/degradation and/or the ~10 checks fired today (429 throttling). SPIC is NOT the trustworthy readout here; the standard-API result is.
- Net: **AlwaysStrong rollback WORKED for Basic.** The entire session's `NO_INTEGRITY` was a SPIC/classic-API artifact. The original "regression 60→0" was SPIC dropping to 0 while the standard-API Basic verdict was fine (the kblack 60 held throughout).

**Current state (good):** MEETS_BASIC_INTEGRITY ✅ with AlwaysStrong active. DEVICE/STRONG still fail — expected: they require real hardware-backed key attestation; AlwaysStrong's TEESimulator provides a _software_ keybox that Google does not honor for Device/Strong on this hardware. Hiding root / SUSFS is NOT needed for Basic (it passes with su visible — su-visibility was a red herring for Basic, as the earlier caveat suspected).

**Guidance for the user / next agent:**

1. **Trust the STANDARD-API checker (kblack), not SPIC's classic-API decode.** For a definitive read, use kblack's Device Integrity ROW (not the composite score).
2. **Ground truth = the real target app.** Most banking/enterprise apps require **MEETS_DEVICE_INTEGRITY**, which is NOT passing. If the user's app only needs Basic, they are good now. If it needs Device, that needs genuine hardware attestation (a valid, unrevoked hardware keybox) — software TEESimulator won't satisfy it; see the STACK 2 / Device-Strong sections.
3. No further module swapping or kernel work is warranted for Basic — it passes.

### UPDATE 2026-12-14 ~13:10 — DEVICE Integrity diagnosis: local stack is correct; failure is SERVER-SIDE (shared-keybox soft-ban / software-TEE), needs a PRIVATE keybox

User's target app needs MEETS_DEVICE_INTEGRITY (not just Basic). Diagnosed why Device fails under AlwaysStrong:

- **Keybox is VALID and NOT revoked.** Full chain checked against Google's attestation CRL (https://android.googleapis.com/attestation/status, 1875 entries): leaf `90e5560d…` (O=TEE) ← `Droid CA3` ← `Droid CA2` ← `Key Attestation CA1` (Google root). None on the CRL; leaf notAfter Dec 16 2026 (not expired). ECDSA, 2 keys, fetched 11:57 today by `asfetch`.
- **Local attestation stack is working:** `supervisor`, `TEESimulator`, `aswatcher`, `zygiskd64-tricky_store` all running; logcat shows `TEESimulator: assembled native cert result uid=… certs=5` (it IS generating attestation chains). `com.google.android.gms` IS in target.txt (608 apps). Security patch spoofed consistently system/vendor/boot = 2026-11-05. No attestation reject/error in logcat.
- **Yet Device = NO (both SPIC and kblack).** Since everything local is correct and the keybox is unrevoked, the rejection is **SERVER-SIDE**: Google **soft-bans the shared `@keyboxstrong` pool keybox for Device Integrity** (heavily-reused leaked keyboxes are denied Device even without CRL revocation), and/or detects the software-TEE (TEESimulator) attestation as non-genuine hardware.

**This is NOT a device-config fix.** Reliable MEETS_DEVICE_INTEGRITY on this unlocked-bootloader rooted phone requires a **PRIVATE, unrevoked keybox that Google still honors** — scarce, usually paid, and subject to ongoing revocation (cat-and-mouse). AlwaysStrong's free `asfetch` pool keybox gets Basic (DroidGuard/PIF) but not Device.

**Options for the user (Device Integrity):**

1. **Source a private keybox** (paid/private channels; ToS gray area — user's decision). Then: disable AlwaysStrong's auto-fetch so it doesn't overwrite it, drop the keybox at `/data/adb/tricky_store/keybox.xml`, keep the matching PIF fingerprint, re-check. May still be revoked later.
2. **Retry periodically** — the pool rotates; a temporarily-honored keybox may yield Device for a while.
3. **Accept Basic-only** — if the app hard-requires Device and no private keybox is available, it won't work reliably. Check whether the app accepts Device OR has a web/alternative path.

Basic remains PASSING with the current setup; this section is only about the additional Device requirement.

### UPDATE 2026-12-14 ~13:20 — Making a MODULAR stack behave like AlwaysStrong (user Q: "how do we get the OTHER modules to work like this?")

On-device teardown of AlwaysStrong (`id=tricky_store`, v1.0.5, authors Evokerr/JingMatrix/Enginex0/osm0sis/KOWX712) to see what it does that a hand-assembled stack doesn't. Analysis only — no modules changed; device left on the working AlwaysStrong. Verdict read from kblack's standard-API Device row (the coordinator's fresh 13:02 result), no new check fired (429 budget preserved).

**1. What's actually KNOWN vs ASSUMED about the earlier modular stacks**

- KNOWN (reliable instrument = kblack, standard API): AlwaysStrong passes **Basic**; Device/Strong fail.
- ASSUMED / UNRELIABLE: the pre-correction "all four stacks fail Basic / NO_INTEGRITY" came from **SPIC (classic API)**, now known to give false negatives. So **we do NOT actually know the KOWX712/TEESimulator/Specter modular stack failed Basic** — that reading was a SPIC/429 artifact and was never confirmed with a standard-API checker. The one genuine modular defect on record is osm0sis **PIF v19 showing zero `PIF/Java` entries on A17** (Build never spoofed → DroidGuard would see CPH2655); the **KOWX712 inject fork did produce a fresh `gms.unstable` fork**, so its injection worked. Bottom line: before concluding the modular stack fails Basic, **re-test it with kblack's Device row**, not SPIC.

**2. What AlwaysStrong does that a manual stack lacks (from its on-device scripts)**

- **Matched keybox + fingerprint, both auto-refreshed.** `keybox_fetch.sh` pulls the keybox from the project pool (`http://evoker.qzz.io/key`, the `@keyboxstrong` pool) with multi-engine fallback + change detection; `autopif4.sh` (osm0sis) crawls developer.android.com for the latest Pixel Canary fingerprint. Both refresh on boot + hourly (`auto_keybox=1`, `auto_fp=1`). A manual stack sets keybox (Specter/kowx712 pool) and PIF fingerprint **independently → they drift**.
- **One fingerprint enforced across EVERY pif file.** `engine.sh`→`engine_pif_targets()` applies the fingerprint + STRONG spoof flags to all of `$MOD/custom.pif.prop`, `$MOD/pif.prop`, `/data/adb/tricky_store/custom.pif.prop`, `/data/adb/tricky_store/pif.prop`. All are currently identical: **Pixel 6a / bluejay / SDK 32 / patch 2026-11-05** (a low, factory-key `DEVICE_INITIAL_SDK_INT=32`, under the RKP threshold). This is exactly the drift the manual stack hit — `/data/adb/pif.prop` = Pixel 11 Pro XL **SDK 37** while the module file said tangorpro **SDK 33** (RKP trigger + inconsistent Build).
- **`prop_unify.sh` closes the `getprop` cross-check gap.** Bare PIF only spoofs `Build.*` **inside** the GMS process; `prop_unify` resetprops the whole `ro.product.*` family + `ro.build.description` + `security_patch` to match the fingerprint, and **scrubs the OEM leak props** (`ro.product.{odm,vendor,product,system_ext}.{model,brand,manufacturer,device,name}`) that would otherwise expose the real OnePlus. A manual stack leaves those at OnePlus values.
- **`conflict_scan.sh` makes it the sole provider.** On every boot it disables standalone TrickyStore, TEESimulator-RS, Specter, PIF forks, MagiskHidePropsConf, TA_enhanced, etc. The manual era's triple-stack (Specter + TrickyStore + PIF) is exactly the conflict this prevents.
- **`classes.dex` collision avoided.** `daemon` launches TEESimulator from **`tee_classes.dex`** (renamed) so PlayIntegrityFork's own `classes.dex` can coexist. Standalone TEESimulator-RS **and** standalone PIF both ship `classes.dex` and can collide.
- **Watchdogs keep spoof live after GMS resets.** `supervisor` + `daemon` + native **`aswatcher`** (inotify on target.txt/Xposed/conflict) + hourly loops re-assert spoof flags and restart the TEE; `engine_enforce_spoof` re-applies flags so an override doesn't silently revert ~1h after boot. A static manual stack can drift after a GMS data wipe or DroidGuard refresh.
- Plus `denylist_gms`, `rom_spoof_block`, `auto_target` (build_target_txt.sh) managed automatically.

**3. Concrete steps to replicate AlwaysStrong's Basic pass with a MODULAR stack**
(Do these only if the user wants modularity; AlwaysStrong already achieves the max — see §4.)

1. **Uninstall AlwaysStrong first** (it shares `id=tricky_store` and its `conflict_scan` disables the standalone modules). One attest provider only.
2. **Attest:** standalone **TEESimulator-RS** (not alongside TrickyStore).
3. **PIF:** **KOWX712 PlayIntegrityFix [INJECT]** (A17-capable, injects — produced a live `gms.unstable` fork here). **Avoid osm0sis v19** (DEX silent on A17 in this device's logs).
4. **Fingerprint:** one matched, low-SDK factory-key profile (e.g. Pixel 6a bluejay **SDK 32**, patch ≤ current) written **identically** to BOTH files KOWX712 reads — `/data/adb/pif.prop` AND the module's `pif.prop`. This fixes the SDK37-vs-SDK33 mismatch.
5. **Replicate `prop_unify`:** reuse AlwaysStrong's `prop_unify.sh` logic (or a resetprop/props module) to set `ro.product.*` + `ro.build.description` + `security_patch` to the fingerprint and scrub the OEM `ro.product.{odm,vendor,product,system_ext}.*` leak props. This is the piece manual stacks omit.
6. **target.txt:** include `com.google.android.gms` and `com.android.vending`.
7. GMS stays **off** the NeoZygisk denylist (so PIF injects). **SUSFS not needed for Basic** (confirmed red herring).
8. Force a fresh DroidGuard fork before checking (`killpi.sh` / kill `gms.unstable`); **never** `pm clear com.google.android.gms`.
9. **Verify with kblack's Device Integrity ROW**, not SPIC.

What was actually misconfigured in the earlier manual attempts: fingerprint drift across pif files (RKP trigger); osm0sis v19 not injecting on A17; triple-stack conflicts; no `prop_unify`; and — the big one — **measuring with SPIC**, which made correct stacks look broken.

**4. Would a modular stack change the DEVICE outcome? NO — dead end, don't chase it.**
Device Integrity depends on the **keybox provenance**, not the module wrapper. AlwaysStrong's keybox is the shared `evoker.qzz.io`/`@keyboxstrong` pool; Specter's is the shared kowx712 pool. Both are heavily-reused public keyboxes that Google **soft-bans for Device** even though the chain is unrevoked (confirmed in the 13:10 section). A modular stack using any shared-pool keybox → **same server-side denial**. Device needs a **private, unrevoked, un-shared** keybox (scarce/paid, cat-and-mouse) regardless of which modules wrap it. So swapping modules will not get Device.

**Recommendation:** AlwaysStrong already delivers the ceiling achievable with a shared keybox (Basic ✅), and does it with less manual upkeep (auto keybox+fingerprint refresh, prop unify, conflict scan, watchdogs). A correctly-built modular stack can **match** Basic but offers **no Device advantage** and more maintenance. Only move to modular for flexibility; for the result, stay on AlwaysStrong. The single thing that would change Device — a private keybox — is independent of this choice.

---

## ATTEMPT 2 — 2026-12-14 (from ~13:20): remove everything, then add back one module at a time

**Method** (from the "Modern Root Hiding Simplified" Reddit guide): turn off every root-hiding and integrity module, check the bare rooted device, then add the modules back in the guide's order (NeoZygisk → TrickyStore-OSS + keybox → PIF → HMA-OSS). Reboot and check cold after each step, and change one thing at a time.
**Instrument:** kblack "Play Integrity Check" (`com.kblack.demo_play_integrity_api`, standard API), reading the **Device Integrity row** only. Before each check, `gms.unstable` is killed so DroidGuard forks fresh (`/data/local/tmp/pi2/killdg.sh`). Checks are spaced 10+ minutes apart.

### Starting state (13:20, before any change)

- Modules (all enabled): NeoZygisk v2.4 (289 debug, `zygisksu`), AlwaysStrong v1.0.5 (`tricky_store`), HMA-OSS Zygisk oss-179, VBMeta Disguiser v1.4.0, Vector v2.2 (3080), Encore Tweaks 5.2.2 (performance only, not an integrity module, so it stays on throughout).
- Last verdict on this state (13:02, kblack Device row): Basic ✅ / Device ❌ / Strong ❌.
- Other things that act at boot outside the module list: `/data/adb/service.d/vd_bl_props_reset.sh` is left behind by VBMeta Disguiser and resetprops the bootloader props even when the module is disabled. For a clean baseline it is moved into the backup dir. `post-fs-data.d/.nohello_cleanup.sh` and `boot-completed.d/hmaoss.sh` only rewrite `module.prop` descriptions, so they stay.
- KSU-Next features (`ksud feature list`): `su_compat` ENABLED, `kernel_umount` disabled (NeoZygisk manages it), `selinux_hide` enabled.
- Every module zip on the device is the latest release (checked against GitHub 13:23): TrickyStore-OSS v3.1.0, PlayIntegrityFork v19, KOWX712 PIF v4.9-inject-s, NeoZygisk v2.4, TEESimulator-RS v6.0.1-282, HMA-OSS oss-179.

**Backups (reversible, taken before any change):** `/data/local/tmp/pi-attempt2-backup-20261214/` (root-only, 0700) holds tgz copies of every module dir (`module-tricky_store-alwaysstrong.tgz` sha256 `793b4ffc…`, plus zygisksu, hma_oss_zygisk, vbmeta_disguiser, zygisk_vector, encore), all of `/data/adb/tricky_store` (`data-adb-tricky_store.tgz` sha256 `b62507a8…`, which includes both keyboxes), and `/data/adb/pif.prop`. To restore AlwaysStrong: `rm -rf /data/adb/modules/tricky_store && tar -xzf …/module-tricky_store-alwaysstrong.tgz -C /data/adb/modules && tar -xzf …/data-adb-tricky_store.tgz -C /data/adb`, then reboot.

### Keybox audit (13:23, no device change)

Only the **public certificate chains** were extracted from the keyboxes. They were checked against Google's live attestation CRL (`android.googleapis.com/attestation/status`, 191,852 bytes):

| File                                         | Chain                                                                                           | Leaf expires            | On CRL? |
| -------------------------------------------- | ----------------------------------------------------------------------------------------------- | ----------------------- | ------- |
| `keybox.xml` (AlwaysStrong pool, active)     | ECDSA, 4 certs: `O=TEE, CN=90e5560d…` ← Droid CA3 ← Droid CA2 ← Key Attestation CA1             | **2026-12-16** (2 days) | No      |
| `keybox.xml.bak` (13 Dec, Specter "TAKR 64") | ECDSA, 5 certs: `CN=Android Keystore Key` ← `O=StrongBox, CN=bbe4db96…` ← Droid CA3 ← CA2 ← CA1 | 2026-12-24              | No      |
| `keybox2.xml`, `keybox3.xml`                 | placeholders (no certs)                                                                         | n/a                     | n/a     |

Both are **RKP-issued chains** (Droid CA2/CA3 intermediates), not classic factory keyboxes. RKP attestation certs are short-lived and tied to one physical device, which makes them easy for Google to deny on the server side without listing them on the public CRL. `keybox.xml.bak` is also malformed as a keybox: its first cert is an ordinary attested key, not an attestation key, so any chain signed with it carries an extra, wrong level. Neither file has an RSA key. **No private or factory keybox is on the device.**

**Note on `/system/bin/su`:** `su_compat` is KSU-Next's sucompat hook, and it is what makes `/system/bin/su` show up. The kernel shows that path only to uids that have been granted root. Every earlier "su is visible" test ran as uid 0 or uid 2000 (shell), and shell has been granted root here, so those tests could not show what an ordinary app sees. GMS (uid 10150, `allow_su: false`) should not see it. That fits Basic passing with su "visible", and it is one more reason su visibility was a red herring.

**How the verdict is read:** kblack's `{}` (Json) button in the top bar shows the decoded standard-API payload, including `deviceIntegrity.deviceRecognitionVerdict` and `requestDetails.timestampMillis`. That timestamp proves the result is fresh and not a cached token. Every verdict below was read there. Helper scripts live on the device in `/data/local/tmp/pi2/` (`status.sh`, `killdg.sh`, `s0_baseline.sh`, `s1_neozygisk.sh`, `s2_trickystore.sh`).

### Step −1 — starting state, cold (13:26:55)

`gms.unstable` was killed, then kblack Check was run. Result: `deviceRecognitionVerdict: [MEETS_BASIC_INTEGRITY]`, PLAY_RECOGNIZED, LICENSED. **Basic ✅ / Device ❌ / Strong ❌**, the same as 13:02.

### Step 0 — bare rooted baseline (reboot 13:28, check 13:36:07)

Disabled (not removed) `zygisksu`, `tricky_store` (AlwaysStrong), `hma_oss_zygisk`, `vbmeta_disguiser` and `zygisk_vector`, and moved `vd_bl_props_reset.sh` aside. Encore stayed on. After the reboot nothing spoofs: `ro.boot.verifiedbootstate=orange`, `vbmeta.device_state` empty, real `ro.build.version.security_patch=2026-12-01`, real fingerprint `OnePlus/CPH2653EEA/OP5D55L1:16/BP2A.250605.015/...`.

- **Verdict: `deviceIntegrity: {}` (NO_INTEGRITY)**. `appRecognitionVerdict` and `appLicensingVerdict` are both **UNEVALUATED**, which is what Google returns when it does not trust the device at all. **Basic ❌ / Device ❌ / Strong ❌.**
- **New finding (logcat during the check):** Finsky's own hardware key attestation **fails on the bare device**: `Finsky: Retry: integrity key attestation record generation failed`, with keystore2 `security_level.rs:805` errors. Finsky asks the real KeyMint for **ID attestation** with `ATTESTATION_ID_BRAND/MANUFACTURER=OnePlus`, `DEVICE=OP5D55L1`, `PRODUCT=CPH2653`, `MODEL=CPH2653`. Those are the values LineageOS reports, but this handset is a **CPH2655**. KeyMint refuses to attest IDs that don't match the ones provisioned at the factory. That is very likely why TrickyStore keeps reporting `teeBroken=true`: the real TEE isn't broken, it rejects mismatched IDs. It makes no difference to Device either way, because the real TEE would also report the unlocked bootloader. It is still worth knowing.
- Interpretation: on the bare device even Basic fails. So the earlier Basic pass came entirely from the module stack, and the next steps show which module provides it.

### Step 1 — + NeoZygisk v2.4 (reboot 13:37, check 13:43:37)

`ksud module enable zygisksu`, then reboot. NeoZygisk initialised properly: `zygiskd64` is running and logcat shows `zygisk-core64` hooking `nativeForkAndSpecialize` and unmapping `libzygisk.so` after specialize. No Zygisk modules are loaded yet.

- **Verdict: `deviceIntegrity: {}`, app and licensing UNEVALUATED.** **Basic ❌ / Device ❌ / Strong ❌.** That is the same as the baseline, as expected: NeoZygisk only loads other modules.

### Step 2 — + TrickyStore-OSS v3.1.0 (installed 13:44)

`ksud module install Tricky-Store-OSS-v3.1.0-172-41383f5-Release.zip`. It installs into the `tricky_store` slot and replaces the disabled AlwaysStrong (the backup tgz restores it). The installer keeps the existing `/data/adb/tricky_store/keybox.xml` (the unrevoked AlwaysStrong-pool RKP keybox, sha256 `faf7f0fa…`) and `target.txt` (608 apps, GMS and Vending included).

- Following the guide's "Get security patch date + save", `security_patch.txt` was set to the device's real patch levels: `system=2026-12-01`, `vendor=2026-09-01`, `boot=2026-12-01`. The original (`2026-11-05` for all three, AlwaysStrong's spoof) is saved as `security_patch.txt.orig` in the backup dir.
- After the reboot (13:45) the `TrickyStoreOSS` daemon wasn't in `ps` at first. It may simply not have started yet when the status check ran. It was started by hand with `nohup sh /data/adb/modules/tricky_store/service.sh &`. From then on it intercepts keystore and serves GMS (uid 10150) keys in software (`createOperation: serving software operation`).
- **Verdict (13:46:31): `deviceRecognitionVerdict: [MEETS_BASIC_INTEGRITY]`, PLAY_RECOGNIZED, LICENSED.** **Basic ✅ / Device ❌ / Strong ❌.**
- **Interpretation, and the key finding of this attempt:** **Basic comes from TrickyStore + the keybox alone, with no PIF and no Pixel fingerprint.** The device is still reporting its real OnePlus `CPH2653EEA` fingerprint. Google's current verdict model (2025+) grades Basic on Android 13+ largely from key attestation, and a chain that is signed by an unrevoked keybox and claims a locked, verified boot is enough for it. Device still fails with the same keybox. That isolates Device to the keybox's standing with Google, not to fingerprint or hiding.

### Step 3 — + PlayIntegrityFork v19 + autopif4 (installed 13:47, reboot, autopif 13:48, check 13:48:43)

`ksud module install PlayIntegrityFork-v19.zip`, then reboot. This time the TrickyStoreOSS daemon **did start by itself at boot** (pid 2731), so the step-2 hiccup was only a slow start. `zygiskd64-playintegrityfix` is running. Then `autopif4.sh` ran: it picked **Pixel 7 Pro / cheetah_beta CANARY ZP11.261016.008**, patch 2026-11-05, `DEVICE_INITIAL_SDK_INT=33`, spoofProvider=0 and spoofSignature=0, with an estimated expiry of 2026-12-16. It also **rewrote TrickyStore's `security_patch.txt`** to `system=202611` (vendor and boot left alone), and it killed `gms.unstable` and Vending itself. The guide's second reboot was skipped, because autopif's built-in kill already gives a fresh DroidGuard fork, and the check killed `gms.unstable` once more anyway.

- **Verdict (13:48:43): `[MEETS_BASIC_INTEGRITY]`**, PLAY_RECOGNIZED, LICENSED. **Basic ✅ / Device ❌ / Strong ❌**, the same as step 2.
- Interpretation: **PIF adds nothing on top of TrickyStore + keybox here.** The Pixel fingerprint neither unlocks Device nor breaks Basic. The Device ceiling is set by the keybox.

### Step 4 — + HMA-OSS Zygisk oss-179 (reboot 13:50)

`ksud module enable hma_oss_zygisk`, then reboot.

- The first check after the reboot (13:52) was still loading after 25 s, and the Json view said "No data available". That was the app being slow, not a verdict, and it was not recorded. The re-run gave the real result.
- **Verdict (13:53:08): `[MEETS_BASIC_INTEGRITY]`**, PLAY_RECOGNIZED, LICENSED. **Basic ✅ / Device ❌ / Strong ❌.** As expected, HMA-OSS only hides the app list from target apps and has no effect on Play Integrity.

### Step 5 — keybox swap (no reboot; TrickyStore-OSS reloads `keybox.xml` live: "Successfully updated 1 keyboxes")

- **5a, 13:54:11:** `keybox.xml.bak` (Specter TAKR 64, the malformed 5-cert StrongBox chain) was swapped in. **Verdict: `deviceIntegrity: {}`, app and licensing UNEVALUATED. Nothing passes.** A broken keybox costs even Basic.
- **5b, 13:55:12:** the pool keybox was restored (sha256 `faf7f0fa…`). **Verdict: `[MEETS_BASIC_INTEGRITY]` again.** That rules out rate limiting as the cause of 5a. There was no 429 in any of today's ten kblack checks spread over 30 minutes; the standard API was not throttled at this rate.

### ATTEMPT 2 — CONCLUSIONS

| Step | Modules active (plus Encore)                     | Basic            | Device | Strong |
| ---- | ------------------------------------------------ | ---------------- | ------ | ------ |
| −1   | AlwaysStrong + NeoZygisk + HMA + VBMeta + Vector | ✅               | ❌     | ❌     |
| 0    | none                                             | ❌ (UNEVALUATED) | ❌     | ❌     |
| 1    | NeoZygisk                                        | ❌ (UNEVALUATED) | ❌     | ❌     |
| 2    | + TrickyStore-OSS + pool keybox                  | ✅               | ❌     | ❌     |
| 3    | + PIF v19 (Pixel 7 Pro canary)                   | ✅               | ❌     | ❌     |
| 4    | + HMA-OSS                                        | ✅               | ❌     | ❌     |
| 5a   | same, malformed TAKR keybox                      | ❌ (UNEVALUATED) | ❌     | ❌     |
| 5b   | same, pool keybox restored                       | ✅               | ❌     | ❌     |

1. **The keybox is the only variable that changed any verdict.** Pool keybox: Basic. Malformed keybox: nothing. No keybox stack: nothing. NeoZygisk, PIF (with a fresh Pixel canary fingerprint), HMA-OSS, VBMeta Disguiser and Vector each made **no difference** to any level. Root hiding is not what limits this device.
2. **Device and Strong are blocked by the keybox's standing with Google.** The pool keybox is unrevoked on the public CRL, but Google evidently doesn't trust it for Device; it is a shared, leaked RKP chain. This matches the 13:10 diagnosis. No module combination gets past it. **Getting above Basic needs a keybox Google currently honours for Device (private or freshly leaked).** That keybox has to be sourced by the user. We do not download keyboxes from untrusted sites on their behalf.
3. **Time-critical:** the pool keybox's leaf cert **expires 2026-12-16 06:14 UTC**. TrickyStore-OSS does **not** auto-refresh keyboxes. **Correction (2026-12-15):** restoring AlwaysStrong does not help either — `https://evoker.qzz.io/key` still returns this same key, so its hourly auto-fetch cannot renew an expiring leaf. Once the leaf expires, Basic will most likely drop to nothing, like step 5a. The only fix is a new keybox in `/data/adb/tricky_store/keybox.xml` before 16 Dec; TrickyStore-OSS reloads the file live.
4. Side findings: (a) on stock IDs, the real KeyMint refuses Finsky's ID attestation because LineageOS reports CPH2653 and the handset is a CPH2655. That likely explains `teeBroken`. (b) `/system/bin/su` comes from KSU-Next `su_compat` and is visible only to root-granted uids. (c) `autopif4.sh` rewrites TrickyStore's `security_patch.txt` (`system=202611`).

**State left on the device (13:56):** NeoZygisk v2.4, TrickyStore-OSS v3.1.0 (pool keybox, target.txt unchanged), PlayIntegrityFork v19 (Pixel 7 Pro canary fingerprint), HMA-OSS oss-179 and Encore are enabled. VBMeta Disguiser and Vector are **disabled**. `vd_bl_props_reset.sh` is still in the backup dir, not in `service.d`. AlwaysStrong was replaced but can be restored from `/data/local/tmp/pi-attempt2-backup-20261214/`. The verdict in this state is **Basic ✅**, the same as before the attempt.

### Step 6 — consistency experiment (17:28–17:33): one Pixel 7 Pro profile across attestation IDs, props and PIF

**Hypothesis:** Device was failing because the forged profile contradicted itself, not because Google denies the pool keybox. Before this step the layers disagreed: DroidGuard saw the PIF Pixel 7 Pro. Finsky's key-attestation ID tags said OnePlus `CPH2653`, taken from `ro.product.{system,vendor,product}.model`. `ro.product.model` and the odm props said `CPH2655`. Vending's Build wasn't spoofed at all.

**Substitutions (both requested modules turned out unsuitable):**

- _PlayIntegrityFixNext_: `daboynb/PlayIntegrityNEXT` has been **archived since 2024-10**, and chiteroman's repo is gone. The maintained successor of that line is **KOWX712 PlayIntegrityFix v4.9-inject-s** (latest release, zip sha256 `bc7a9d92…`). It replaced osm0sis v19 in the `playintegrityfix` slot, so only one PIF is active. osm0sis's `custom.pif.prop` is backed up.
- _DeviceIdChanger_ (`sidex15/deviceidchanger`) only changes the **SSAID/Android ID**. It doesn't touch attestation IDs or build props, so it can't make the profile consistent. Not installed. Vector wasn't needed, so it stays disabled.

**What was set:**

- KOWX712 `pif.prop` and `/data/adb/pif.prop` are identical: `google/cheetah_beta/cheetah:CANARY/ZP11.261016.008/16754936`, MODEL=Pixel 7 Pro, BRAND/PRODUCT/DEVICE set, `SECURITY_PATCH=2026-11-05`, SDK 33, **`spoofVendingBuild=true`**, `DEBUG=true`. The previous `/data/adb/pif.prop` is in the backup dir as `data-adb-pif.prop.pre-consistency`.
- New `/data/adb/post-fs-data.d/pi2_attest_ids.sh` resetprops `ro.product.{brand,manufacturer,model,device,name}_for_attestation` to `google / Google / Pixel 7 Pro / cheetah / cheetah` before zygote starts. Android's `Build.*_FOR_ATTESTATION` reads exactly those props, so the key-attestation ID tags match the Pixel profile, and nothing else on the system changes. Delete the file and reboot to undo.
- Unchanged: the pool keybox in TrickyStore-OSS (sha256 `faf7f0fa…`) and `security_patch.txt` (`system=202611`).

**Verification:** after the reboot, `getprop` shows all five `_for_attestation` props set. On a fresh `gms.unstable` fork (pid 9579), PIF logs `Set 'MODEL' to 'Pixel 7 Pro'`, FINGERPRINT=cheetah_beta…, `[PROP-VIRT] installed 10 overrides`. TrickyStoreOSS serves GMS's `checkin_attestation` keypair from the keybox.

**Verdict:** the first check after boot sat on kblack's loading screen ("No data available"), which is app slowness, so it wasn't recorded. Two real reads followed: **17:31:26** and **17:32:37** (the second with PIF injection confirmed in logcat). Both were **`[MEETS_BASIC_INTEGRITY]`**, PLAY_RECOGNIZED, LICENSED. **Basic ✅ / Device ❌ / Strong ❌.** No 429.

**Interpretation:** an internally consistent Pixel profile doesn't lift the cap. Combined with steps 2–5, where Basic was present or absent depending only on the keybox, this **confirms the pool keybox itself is what's blocking Device**. The only remaining path to Device or Strong is a keybox Google currently honours (private, or freshly leaked and unflagged), sourced by the user.

**State left on the device:** NeoZygisk, TrickyStore-OSS (pool keybox), **KOWX712 PIF v4.9-inject-s (Pixel 7 Pro)**, HMA-OSS and Encore are enabled. `pi2_attest_ids.sh` is active. VBMeta Disguiser and Vector are disabled. Verdict: Basic ✅. The pool keybox's 2026-12-16 expiry warning from the attempt-2 conclusions still applies.

### Step 7 — NeoZygisk → ZygiskNext v1.5.3 (17:35–17:40)

ZygiskNext v1.5.3 (`Zygisk-Next-1.5.3-880-22a1bf5-release.zip`, sha256 `186a0a26…` matching GitHub's asset digest) was installed. It uses the same module id `zygisksu`, so it replaced NeoZygisk; `module-zygisksu.tgz` in the backup dir restores NeoZygisk. Everything else stayed as in step 6.

- ZygiskNext initialised: `znctl status` shows `zygote_states:1`, `inject_state:1`, root KernelSU, `enforce_denylist:2` (just_umount). Module description: `[✅zygote, Root: ✅KernelSU, UM, AM, ZL]`. `zn-zygisk-companion64 playintegrityfix` is running, HMA-OSS reports its system service loaded, and TrickyStoreOSS is up.
- The first check (17:37) is void: the screen locked mid-check and the screenshot shows the keyguard. Two real checks followed: **17:38:05** and **17:39:35**. In the second, a fresh `gms.unstable` fork (pid 7444) logged `PIF: Set 'MODEL' to 'Pixel 7 Pro'`, so injection works under ZygiskNext. **Both gave `[MEETS_BASIC_INTEGRITY]`. Basic ✅ / Device ❌ / Strong ❌.**
- Interpretation: the Zygisk implementation makes no difference, as expected. Injection was never the limit; the keybox is.

---

## ATTEMPT 2 — PHASE 3 REBUILD (2026-12-14, 17:40–18:11): wipe everything, rebuild from scratch with the ReZygisk-guide stack

At the user's request the whole modular stack was removed and rebuilt from a clean slate with an older guide's stack (ReZygisk + Treat Wheel instead of NeoZygisk), at the latest version of every module (per the tech-currency rule, not the guide's pinned versions). One layer at a time, reboot and verify after each.

### Phase 1 — clean slate (17:40–17:43)

- **Full fresh backup first:** `/data/local/tmp/pi3-backup-20261214-174148/` (root-only). Holds `data-adb-modules.tgz` (every module dir, sha256 `6699c338…`), `data-adb-integrity-data.tgz` (`tricky_store`, `pif.prop`, boot-script dirs, lspd, etc., sha256 `93d478c2…`), `data-misc-hma.tgz`, `hma-app-data.tgz`, `hma_oss_manager.apk`, and the SUSFS autoload state. The earlier `pi-attempt2-backup-20261214` dir was preserved untouched.
- **Removed:** ZygiskNext, TrickyStore-OSS, PIF, HMA-OSS (+ manager app), VBMeta Disguiser, Vector — modules and their data (`/data/adb/tricky_store`, `pif.prop`, `lspd`, `vbmeta_disguiser`, `zygisksu`, `/data/misc/hide_my_applist_*`). Also cleared stale leftovers (specter, nohello, susfs4ksu, VerifiedBootHash) and the scripts added earlier (`pi2_attest_ids.sh`, the hma/zn/nohello cleanup scripts). SUSFS guard-LKM autoload disabled.
- **Kept:** KernelSU-Next and Encore.
- **Confirmed clean after reboot:** module list = Encore only; no zygisk/tricky/lspd processes; HMA app gone; verifiedbootstate=orange. (No integrity check — the bare state is already known NO_INTEGRITY from steps 0–1.)

### Phase 2 — rebuild, latest versions, verify each layer

All zips downloaded fresh from GitHub, sha256 verified against the release asset digest.

| Layer            | Module                                           | Version       | Verified after reboot                                                                                                                                       |
| ---------------- | ------------------------------------------------ | ------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------- |
| a. SUSFS         | —                                                | **SKIPPED**   | Needs a `CONFIG_KSU_SUSFS` GKI kernel; ruled out on this device (no compatible prebuilt, bootloop risk). No kernel/boot flashed.                            |
| b. Zygisk        | **ReZygisk**                                     | v1.0.0 (515)  | `[Monitor: ✅, ReZygisk 64-bit: ✅]`; zygiskd64 + zygisk-ptrace64 running                                                                                   |
| c. Hiding helper | **Treat Wheel**                                  | 0.0.11        | companion `zygiskd64-treat_wheel` running                                                                                                                   |
| d. Attestation   | **TrickyStore-OSS** + **Tricky Addon (KOWX712)** | v3.1.0 + v4.4 | daemon serves keystore; Addon `TA_utl` present. Pool keybox (sha256 `faf7f0fa…`) + 608-app target list restored from backup; patch dates set to real values |
| e. Build spoof   | **PlayIntegrityFork**                            | v19           | PIF companion running; fingerprint set (below)                                                                                                              |
| g. Boot spoof    | **VBMeta Disguiser**                             | v1.4.0        | verifiedbootstate=green, device_state=locked, vbmeta digest set `9f77ff2a…`                                                                                 |
| h. Xposed        | **Vector (LSPosed fork)**                        | v2.2 (3080)   | `vectord` running, VectorZygiskBridge serving binder                                                                                                        |
| i. App hiding    | **HMA-OSS**                                      | oss-179       | `[✅ System service loaded]`, manager installed                                                                                                             |
| j. IsolPolicy    | —                                                | **SKIPPED**   | No trustworthy source — only 0–2★ GitHub repos; not installing unvetted code                                                                                |

- **Zygisk choice:** this stack uses ReZygisk + Treat Wheel (per the guide) rather than NeoZygisk. Both are "only one Zygisk impl at a time"; ReZygisk took the `zygisksu` slot.
- **Addon:** KOWX712's original v4.4 (the Enginex0 enhanced fork is blocked by KSU's own safety check). The Addon's "valid keybox" fetch was **not** used — it downloads from third-party keybox sites; the existing pool keybox was restored from backup instead.

### Layer e — the Wallet fingerprint rule (PIF Action)

The PIF Action (`autopif4.sh`) first picked **Pixel 11 (cubs, SDK 37)** because its `-m` flag force-matches the real device. Per the guide's Wallet fix (Pixel 9+ fingerprints break Wallet attestation), I added `skipmatchdevice` and re-ran until it produced a Pixel 8-or-lower profile: it went Pixel 9a → then **Pixel 7 (panther_beta CANARY ZP11.261016.008, SDK 33, patch 2026-11-05)**, which is what's now set. Action logs are clean.

### Layer f — cache clear (per guide)

`pm clear --cache-only` on `com.google.android.gms`, `com.google.android.apps.walletnfcrel`, `com.android.vending` (14M/14M/10M → ~0; **data untouched**), then force-stopped, then reboot.

### TrickyStore daemon boot race (recurring, minor)

On two of the boots in this phase, `TrickyStoreOSS` was not in `ps` right after boot. Its first keystore-binder registration is denied and `service.sh` exits without retrying (`Backdoor access denied for binder`, then on a manual start `Backdoor access granted` and it registers fine). Starting `service.sh` by hand fixed it each time, and it started on its own on later boots. It looks like a boot-time ordering race, not a config fault. If Basic ever drops right after a reboot, re-run `sh /data/adb/modules/tricky_store/service.sh` or reboot again.

### Final stack verdict (cold, 18:11:36)

Full stack up (ReZygisk, Treat Wheel, TrickyStore-OSS + Addon, PIF Pixel 7, VBMeta Disguiser, Vector, HMA-OSS, Encore — 9 modules). `gms.unstable` killed first; standard-API read from kblack's Json view. **`[MEETS_BASIC_INTEGRITY]`. Basic ✅ / Device ❌ / Strong ❌.** No 429. Same ceiling as every other stack: the keybox sets the Device limit.

### HMA-OSS blacklist template + scope (applied to 87 apps)

- **Template "ROOT-HIDE (pi3)":** blacklist of 17 packages — KSU-Next manager, KSU WebUI, Shizuku, Termux (+Hub), HMA manager, Swift Backup, Root Checker, and the detectors/checkers (byxiaorun, Duck Detector, SPIC, kblack, Nikolas, Native Check, App List Detector), plus F-Droid and APKMirror installer.
- **Applied to 87 installed target apps** (all verified present): the 10 integrity/root checkers; 54 banking/finance/wallet/brokerage/crypto/benefits apps (Ally, Chase, Citi, Discover, BofA, Capital One, US Bank, Wells Fargo, Santander, Schwab, Fidelity, E*TRADE, Robinhood, Coinbase, Coinbase Wallet, Crypto.com, PayPal, Venmo, Zelle, Cash App, Google Wallet, Google Pay IN, Chime, Current, SoFi, Monarch, Mint, Rocket Money, Empower, Honeydue, Credit Karma, Experian, TransUnion, KeyBank, DCU, Jack Henry, FIS, SEI, Nationwide, Voya, ING, Netspend ×3, generic CC apps, Apex Card, MaxRewards, Aon, Alight, Benefitfocus, Lighthouse HSA); and 23 Microsoft/Intune/work/MFA apps (Company Portal, Authenticator, Outlook, Teams, Edge, OneDrive, Word/Excel/PowerPoint/OneNote, SharePoint, To Do, Stream, Link to Windows, Remote Desktop, Azure, Workday, ServiceNow, Jira, Slack, Duo Mobile, VIP Access, Google Admin).
- Each scope entry applies the template + HMA's root/detector/xposed/sus presets + hides the installation source. After a reboot HMA loaded the scope and began filtering (`shouldFilterApplication` fired for Outlook and Authenticator).
- **Root grant / umount:** no target app has root (`allow_su:false` for all), and every non-root app already gets module umount via the KSU-Next global default (`umount_modules:true`). Nothing per-app to set.
- **MDM note (user acknowledged):** hiding root from Intune Company Portal makes this device appear compliant to the user's employer MDM. The user explicitly asked for this on their own device; recorded here per the standing instruction-source rule.

### Duck Detector trace audit (18:08, Duck Detector itself in the hidden scope)

Duck Detector was added to the HMA scope first, then its full scan was run so it sees what a hidden target app sees. Dashboard: **4 Danger, 4 Warning, 22 clear/info.** What still leaks:

- **Mount (Danger):** "The Android 17 `zygote_next` native isolated-service path exposed root-managed mount records." — ReZygisk's isolated-service mounts are visible via the A17 zygote_next path. (NeoZygisk's `umount_modules` is on, but this native path is outside it.)
- **SELinux (Danger):** "Enforcing, but controlled Netlink socket relabels recognized root-framework policy." Recognized contexts: `u:r:ksu:s0`, `u:object_r:ksu_file:s0`, `u:object_r:xposed_data/file`, `u:r:adbroot:s0`, `u:object_r:zygisk_file:s0`. A DirtySepolicy-style probe reported `shell -> su` transition allowed. **KSU-Next's own SELinux contexts are present in live policy** — unhideable without a SUSFS/sepolicy-scrubbing kernel.
- **Zygisk (Danger):** "System ptrace evidence detected." ReZygisk injects via ptrace (zygisk-ptrace64), which is detectable. (A ptrace-free impl or SUSFS would be needed to hide it.)
- **TEE (Danger):** attestation chain verifies to Google root, StrongBox chain verified, and **not in the revocation feed** (both main and StrongBox chains refreshed online — unrevoked). BUT: **`RKP map[3]=Xiaomi` vs `ro.product.manufacturer=OnePlus`: mismatched.** The pool keybox is a leaked **Xiaomi** RKP keybox on an OnePlus device — a provenance mismatch. Also "TEE Simulator generate-mode fingerprint: Review" (software-generated attestation). **This is the concrete, independent confirmation of why Device fails server-side:** the keybox provenance doesn't match the device, and the attestation is software-generated — exactly what Google denies for Device even when the chain isn't revoked.
- **Warnings:** ADB Runtime "ADB enabled" (USB debugging is on for this work — turn it off for real use); Custom ROM "2 ROM signatures + 1 native symbol trace" (LineageOS is detectable); Dangerous Apps "platform behavior mismatch" (borderline, re-evaluated to clear on a later pass); Memory "reduced native coverage".
- **Clear:** Bootloader "Locked and attested verified", Kernel Check, LSPosed (no Xposed runtime signal — Vector hides itself), Play Integrity Fix (no residue), Root Managers (no root manager apps — HMA hides them), Virtualization, SU ("No root indicators"), ART Runtime.

**Audit takeaway:** app-list hiding (HMA) and module umount successfully hide the root _apps and managers_ (Root Managers clear, SU clear, LSPosed clear), but **native kernel-level traces remain** — the ptrace injection, the KSU SELinux contexts, and the ReZygisk mount records. These need a SUSFS-patched kernel to hide, which is ruled out here. None of them stops **Basic** (which passes), but they would be visible to an app doing deep native root detection beyond Play Integrity.

### PHASE 3 — bottom line

Rebuilding from scratch with the ReZygisk/Treat-Wheel guide stack, latest versions, reproduces exactly the earlier result: **Basic ✅, Device ❌, Strong ❌.** Duck Detector independently pinpoints the Device blocker as the **Xiaomi-provenance pool keybox + software attestation**, not any module or fingerprint. The conclusion from the earlier attempts stands unchanged: **Device/Strong require a private, unrevoked keybox whose provenance Google still honours, which the user must source.** The keybox leaf still expires **2026-12-16** and TrickyStore-OSS does not auto-refresh it.

**Device state left running (Basic ✅):** ReZygisk, Treat Wheel, TrickyStore-OSS + Addon, PIF (Pixel 7), VBMeta Disguiser, Vector, HMA-OSS (template applied to 87 apps), Encore. Backups in `/data/local/tmp/pi3-backup-20261214-174148/` and `/data/local/tmp/pi-attempt2-backup-20261214/`.

---

## UPDATE — 2026-12-14 ~18:00–18:50 — TrickyStore-autofetch trial (vetted, tested, REMOVED)

Goal: try `R05P0/TrickyStore-autofetch` — a module that auto-fetches a non-revoked keybox (+ optional PIF fingerprint renewal) from public pools, revocation-aware against Google's CRL, with a WebUI. Vet first; install + test only if trustworthy.

### Mid-session crash (NOT caused by this work)

While reconnecting adb, the device **soft-rebooted on its own** (~18:19). Root cause from `/data/system/dropbox` watchdog reports: a **system_server watchdog** — a runaway **`tar` (pid 30294) pegged a CPU core at 99% in KERNEL mode** for the whole window, blocking `ActivityManagerService`'s monitor thread 15s→71s → forced soft reboot (bootreason=`reboot`, no kernel panic). That `tar` was **not** issued by this work (no module was installed at the time). A `tar` stuck at 99% _kernel_ CPU is the signature of a filesystem walk livelocking on a module's **magic-mount namespace** (the HMA-OSS / ReZygisk root-hiding stack) — flagged as an existing-stack stability risk. Device recovered to a normal boot; post-reboot cold check = **Basic ✅** (LICENSED / PLAY_RECOGNIZED / MEETS_BASIC_INTEGRITY), daemon + ReZygisk all healthy.

### Vet — PASSED

- Pure, non-obfuscated shell (~4 scripts, no compiled binary — only PNG/SVG assets). **Writes only** to `/data/adb/tricky_store/keybox.xml`; never touches other modules' files.
- Full repo + release-zip URL/exfil audit: the **only** network endpoints are Google's CRL (`android.googleapis.com/attestation/status`) and two **public** community keybox pools on `raw.githubusercontent.com` (`Yurii0307/yurikey`, `dare-devil-ex/keyboxxBot`), plus its own self-update URLs. No POST / `--data` / `eval` / pipe-to-sh / telemetry / author-owned data sink anywhere.
- Release v1.4.1 zip sha256 `5c7046489fd40cca4b88bc465ccf589015226f3f6bfaaa3f830597258132d351` matches GitHub's digest exactly (47908 B); zip == audited repo. Apache-2.0, real multi-release history. Author obscure (6★, 1 follower) but code transparency offsets that.
- It **coexists** with TrickyStore-OSS (it is a keybox manager, not an attestation provider) — the "one attestation provider" rule stays satisfied.

### Key finding BEFORE testing: current pool keybox expires in 2 DAYS

> **Confirmed 2026-12-15:** the pool still serves this same key (serial `90e5560d…`), unrevoked, with the same 2026-12-16 06:14 UTC leaf. AlwaysStrong's auto-fetch therefore cannot renew it.

The active pool keybox leaf (`serial 90e5560dc356e8d28f3db490f1ae1f3a`, RKP chain Droid CA3→CA2→Key Attestation CA1) **expires 2026-12-16 06:14 UTC** — confirmed by parsing `keybox.xml`. After that the stack loses even Basic unless the keybox is replaced. **The user must source a fresh keybox before 2026-12-16.**

### Test — autofetch's sources do NOT help (one actively regresses)

Installed the module (sha256-verified on device), set `RENEW_PIF=0` to hold PIF constant and isolate the keybox as the only variable, and drove a one-shot fetch through the module's own vetted code:

| Source                     | Serial      | Revoked? | Leaf expiry         | Cold verdict                                                                       |
| -------------------------- | ----------- | -------- | ------------------- | ---------------------------------------------------------------------------------- |
| **pool (current)**         | `90e5560d…` | no       | 2026-12-16 (**2d**) | **Basic ✅** / Device ❌ / Strong ❌                                               |
| **yurikey**                | `bb0d83fa…` | no       | **EXPIRED −13d**    | n/a — module correctly skips (expired)                                             |
| **ddex** (`t.me/lonemods`) | `790431c7…` | no       | 2026-12-21 (6d)     | **EMPTY — all `UNEVALUATED`, `deviceIntegrity:{}`, "0 Secure"** (loses even Basic) |

- The ddex result was **reproduced twice** (fresh tokens 18:41, 18:44) — not a 429 transient.
- **Control:** reverting to the pool keybox (same daemon-restart + DroidGuard-kill procedure) restored **LICENSED / PLAY_RECOGNIZED / MEETS_BASIC_INTEGRITY** (18:46) → proves the empty verdict is caused by the ddex keybox, not by any breakage.
- Mechanism: the ddex RKP key makes TrickyStore produce an attestation Google's backend rejects so hard the whole token comes back unevaluated (worse than the pool key's graceful Basic fallback). **Cause found 2026-12-15:** its Droid CA2 certificate is corrupt (see the keybox replacement audit below).

### Disposition — module REMOVED

With `AUTO_INSTALL=1`, once the pool keybox expires 2026-12-16 the module would auto-swap in the harmful ddex key (expired/revoked → "fetch replacement"), dropping the device to an empty verdict. Since it provides **zero** benefit here and poses a regression risk, the staged module was **uninstalled and both copies deleted** (`/data/adb/modules{,_update}/trickystore_autofetch`); its data dir and temp files cleaned. The module had **never activated** (installed post-boot; its boot service never ran), so removal is clean and no reboot was needed.

### Bottom line

TrickyStore-autofetch is **safe and works mechanically**, but its public sources can't beat this device's blocker: leaked RKP keyboxes are **server-side-rejected** for Device/Strong, and the only non-expired public key (ddex) is additionally so broken it drops the entire verdict. Conclusion from all prior attempts stands unchanged: **Device/Strong need a private, unrevoked keybox Google still honours, which the user must source — and urgently, before the pool keybox expires 2026-12-16.**

**Device left in the known-good state:** original 9-module stack (TA_utl, encore, hma_oss_zygisk, playintegrityfix, rezygisk, treat_wheel, tricky_store, vbmeta_disguiser, zygisk_vector), **pool keybox restored** (600 perms), TrickyStore-OSS daemon running, **Basic ✅**. Keybox backup kept at `/data/local/tmp/tsa_backup/keybox.xml`.

---

## UPDATE — 2026-12-15 — keybox replacement audit (vetted pools and T.A.K.R. entries 65–67)

The pool keybox expires **2026-12-16 06:14 UTC**. This audit re-checked the four vetted keybox sources, first on 2026-12-15 and again at **23:20 UTC** the same day. Only the public certificate chains were read from each `keybox.xml`. Each chain was checked against Google's live attestation CRL (`https://android.googleapis.com/attestation/status`) and parsed with `openssl`. Re-checked again at **2026-12-16 02:29 UTC**: the pool URL still serves the same key (`90e5560dc356e8d28f3db490f1ae1f3a`, expires 06:14:28 UTC), yurikey is still expired, and ddex still has the corrupt Droid CA2. The T.A.K.R. list still has 67 entries and entries 65, 66 and 67 are unchanged. **Later on 2026-12-15 the user downloaded and tested entries 65, 66 and 67 on the device: all three gave Basic only, and T.A.K.R. 65 is now installed. See the "Keybox swap" update below.**

### Audit results

| Source                                          | Leaf serial                                            | Leaf notAfter (UTC)          | On CRL? | Result                                                                                                                                    |
| ----------------------------------------------- | ------------------------------------------------------ | ---------------------------- | ------- | ----------------------------------------------------------------------------------------------------------------------------------------- |
| Pool (`https://evoker.qzz.io/key`)              | `90e5560dc356e8d28f3db490f1ae1f3a`                     | 2026-12-16 06:14             | No      | 4 certs parse; ECDSA; gives Basic; replaced on the device by T.A.K.R. 65. This is the same key as T.A.K.R. entry 57.                      |
| yurikey (`Yurii0307/yurikey`)                   | `bb0d83fa2a47a1ae54c8c359778aaf35`                     | **expired 2026-12-01 02:19** | No      | **Unusable.** The leaf expired on 2026-12-01.                                                                                             |
| ddex (`dare-devil-ex/keyboxxBot`)               | `ea0a689e1367a23ff52e382c4950352d`                     | 2026-12-26 08:19             | No      | **Harmful.** Still has a corrupt Droid CA2 certificate. The file changed since the first audit (old leaf `790431c7…`, expiry 2026-12-21). |
| T.A.K.R. entry 66 (`https://keybox.kowx712.cc`) | `ea0a689e1367a23ff52e382c4950352d` (checked on the PC) | 2026-12-26 08:19:10          | No      | OnePlus RKP, `APPROVED`, `certs_issued 1`, device class TABLET. Tested: **Basic only**. Not installed.                                    |
| T.A.K.R. entry 65 (`https://keybox.kowx712.cc`) | `9b7c9a4fee3498ea378e191481d13ba0` (checked on the PC) | 2026-12-24 22:56:57          | No      | OnePlus RKP, `NOT_APPROVED`, `certs_issued 64`. Tested: **Basic only**. **Installed on 2026-12-15 23:17 UTC.**                            |
| T.A.K.R. entry 67 (`https://keybox.kowx712.cc`) | `4773c678fec6dbd1c1adf0daf5498190` (checked on the PC) | 2026-12-27 06:38:31          | No      | Xiaomi RKP, `NOT_APPROVED`, `certs_issued 64`. Tested: **Basic only**. Not installed.                                                     |

**ddex:** the file changed since the first audit. It now serves leaf `ea0a689e1367a23ff52e382c4950352d` (notAfter 2026-12-26 08:19:10 UTC, the same expiry second as T.A.K.R. entry 66), not the old leaf `790431c7…`. Its Droid CA2 certificate is still corrupt: the DER header declares 612 bytes of content (616 bytes in total), but the certificate is 621 bytes long. `openssl asn1parse` stops with `ASN1_get_object:too long`. The new ddex leaf has the same serial and expiry as T.A.K.R. entry 66, so the ddex file is a copy of entry 66 with a broken CA2. The empty-verdict test above ran on the old ddex leaf; the new file has the same broken CA2, so do not install it. Download a candidate from T.A.K.R. itself, not from ddex.

**Pool key = T.A.K.R. entry 57.** The active pool key and T.A.K.R. entry 57 have the same serial, the same expiry, a Xiaomi RKP chain, `NOT_APPROVED`, and `certs_issued 64`. The pool key is a copy of that entry, so another pool fetch cannot replace it.

**T.A.K.R. pool (re-checked 2026-12-16 02:29 UTC):** the list has 67 entries. Entries 66 and 67 are new; entry 65 is unchanged. The download endpoint needs a Cloudflare Turnstile token (`{"error":"token not found"}` on `/download/65`). Do not bypass the captcha. The user downloaded entries 65, 66 and 67 in a browser and checked them on the PC: all three chains have 4 certs, verify to Key Attestation CA1, and are not on the CRL. All three gave **Basic only** on the device.

**T.A.K.R. entry 66 (new, best candidate):** OnePlus RKP provenance, matching this OnePlus 13. The API reports:

- marked valid; 4 certs, ECDSA
- leaf notAfter **2026-12-26 08:19:10 UTC**
- RKP manufacturer **OnePlus**, `APPROVED` (entry 65 is `NOT_APPROVED`)
- security patch 20250901, `vb_state` orange
- `certs_issued 1` (entry 65 has 64)

**T.A.K.R. entry 65:** still valid, with OnePlus RKP provenance. The API reports:

- marked valid; 4 certs, ECDSA
- leaf notAfter **2026-12-24 22:56:57 UTC**
- RKP manufacturer **OnePlus**, `NOT_APPROVED`
- security patch 20261101, `vb_state` orange
- `certs_issued 64`

**T.A.K.R. entry 67 (new):** Xiaomi RKP provenance, like the pool key. The API reports:

- marked valid; 4 certs, ECDSA
- leaf notAfter **2026-12-27 06:38:31 UTC**
- RKP manufacturer **Xiaomi**, `NOT_APPROVED`
- security patch 20260501, `vb_state` orange
- `certs_issued 64`

**Outcome: entry 65 was installed** on 2026-12-15 23:17 UTC. It has OnePlus RKP provenance and does not carry entry 66's TABLET device class. Entry 67 has the latest expiry, but its Xiaomi provenance matches the pool key that Google already refuses for Device.

### Check for an automatic keybox overwrite

If AlwaysStrong is installed, its hourly auto-fetch overwrites a manual keybox. Check this first:

```bash
adb shell su -c "grep -rl auto_keybox /data/adb/tricky_store /data/adb/modules/tricky_store"
```

If the command finds a file, disable the auto-fetch before you install a manual keybox.

### Backup, install and revert commands

Back up the current keybox:

```bash
adb shell su -c "cp /data/adb/tricky_store/keybox.xml /data/local/tmp/keybox-pool-20261215.xml"
adb shell su -c "chmod 600 /data/local/tmp/keybox-pool-20261215.xml"
```

Install the replacement. TrickyStore-OSS reloads `keybox.xml` live ("Successfully updated 1 keyboxes"), so no reboot is needed:

(`keybox-takr65.xml` below is the file you downloaded from T.A.K.R. entry 65. For another entry, use that file name.)

```bash
adb push keybox-takr65.xml /data/local/tmp/keybox-takr65.xml
adb shell su -c "cp /data/local/tmp/keybox-takr65.xml /data/adb/tricky_store/keybox.xml"
adb shell su -c "chmod 600 /data/adb/tricky_store/keybox.xml"
adb shell su -c "sh /data/adb/modules/playintegrityfix/killpi.sh"
```

Then run one **kblack** check and read the Device Integrity row (`{}` Json view). Do not use SPIC.

Revert to the backed-up pool keybox:

```bash
adb shell su -c "cp /data/local/tmp/keybox-pool-20261215.xml /data/adb/tricky_store/keybox.xml"
adb shell su -c "chmod 600 /data/adb/tricky_store/keybox.xml"
adb shell su -c "sh /data/adb/modules/playintegrityfix/killpi.sh"
```

**Result (tested on 2026-12-15):** entries 65, 66 and 67 all gave Basic only. Entry 65 is installed and expires 2026-12-24 22:56 UTC. Device and Strong still need a private keybox.

---

## UPDATE — 2026-12-15 16:25 EST — Cold retest (one check, after ~22h uptime)

**State:** unchanged known-good 9-module stack (TA_utl, encore, hma_oss_zygisk, playintegrityfix, rezygisk, treat_wheel, tricky_store, vbmeta_disguiser, zygisk_vector), none disabled; TrickyStoreOSS daemon up; pool keybox (`90e5560d…`) still active. Device up 21h58m since the 18:19 soft reboot.

**Procedure:** `killdg.sh` (kill `gms.unstable`, force-stop kblack + Play Store), then **one** kblack Check, verdict read from the `{}` Json view. Logcat: TrickyStoreOSS served the cached `integrity.api.key.alias` key, Finsky generated the attestation record, **no 429 / IntegrityException**.

**Verdict:** `requestDetails.timestampMillis = 1797369922062` (= 2026-12-15 21:25:22 UTC, fresh). `deviceRecognitionVerdict: [MEETS_BASIC_INTEGRITY]`, PLAY_RECOGNIZED, LICENSED. **Basic ✅ / Device ❌ / Strong ❌**, same as every prior standard-API read. Screenshot: `/data/local/tmp/pi2/p5_retest-json.png`.

**Takeaway:** the 429 caveat in PR #205 does not change the conclusion: a cold, unthrottled read matches. Basic is stable across ~22h of uptime. **Still outstanding:** the pool keybox leaf expires **2026-12-16 06:14 UTC**; expect Basic to be at risk after that unless a fresh private keybox is installed.

---

## UPDATE — 2026-12-15 16:30–16:37 EST — Keybox swap: T.A.K.R. 65 / 66 / 67 (replaces the expiring pool key)

**Why:** the pool keybox (`90e5560d…`, the same key as T.A.K.R. 57) expires **2026-12-16 06:14 UTC**. The user downloaded three newer T.A.K.R. entries from `keybox.kowx712.cc` (the download needs a captcha, so the user fetched them by hand).

**Checked on the PC first** (openssl + Google's live CRL at `android.googleapis.com/attestation/status`, 1,325 entries):

| Entry       | Leaf serial                        | Leaf expires (UTC) | Chain                                              | On CRL        | Private key ↔ leaf |
| ----------- | ---------------------------------- | ------------------ | -------------------------------------------------- | ------------- | ------------------ |
| T.A.K.R. 65 | `9b7c9a4fee3498ea378e191481d13ba0` | 2026-12-24 22:56   | 4 certs, each verifies, root = Key Attestation CA1 | clean (all 4) | match              |
| T.A.K.R. 66 | `ea0a689e1367a23ff52e382c4950352d` | 2026-12-26 08:19   | same                                               | clean         | match              |
| T.A.K.R. 67 | `4773c678fec6dbd1c1adf0daf5498190` | 2026-12-27 06:38   | same                                               | clean         | match              |

The certificates do not carry the RKP manufacturer (only the site's metadata does), so OnePlus vs Xiaomi provenance could not be checked locally.

**Procedure (no reboot, current 9-module stack):** `/data/local/tmp/kbswap.sh <file>` copies the keybox in (root:root 600), kills and restarts `TrickyStoreOSS` via `service.sh` (log: `Successfully updated 1 keyboxes`), then `killdg.sh`. One kblack check per key, read from the Json view. The check script aborts if kblack is not in front (the first attempt ran while Spotify was foreground and was discarded).

**Proof each test used the new key:** after each swap TrickyStore logged `Generating EC keypair` for Play Store's `integrity.api.key.alias`, and the persisted key file `/data/adb/tricky_store/keys/10143/*.bin` contained the new leaf serial (and not the old one).

| Key                 | Time (UTC) | Verdict                                              |
| ------------------- | ---------- | ---------------------------------------------------- |
| T.A.K.R. 65         | 21:33:35   | `[MEETS_BASIC_INTEGRITY]`, PLAY_RECOGNIZED, LICENSED |
| T.A.K.R. 67         | 21:34:37   | `[MEETS_BASIC_INTEGRITY]`, PLAY_RECOGNIZED, LICENSED |
| T.A.K.R. 66         | 21:35:20   | `[MEETS_BASIC_INTEGRITY]`, PLAY_RECOGNIZED, LICENSED |
| T.A.K.R. 67 (final) | 21:36:20   | `[MEETS_BASIC_INTEGRITY]`, PLAY_RECOGNIZED, LICENSED |

No 429. **Basic ✅ / Device ❌ / Strong ❌ on all three.** These keys keep Basic alive past tonight's expiry, but none gets Device: shared-pool keys are still refused server-side, whatever their provenance.

**Left running:** **T.A.K.R. 67** (sha256 `6c70cec8…`, expires 2026-12-27 06:38 UTC). The old pool key is saved at `/data/local/tmp/pi4-backup-20261215/keybox.pool.xml`; 65 and 66 stay at `/data/local/tmp/kb_takr65.xml` / `kb_takr66.xml`. **Next expiry: 2026-12-27** — swap in a newer entry before then.

**Still staged (applies on next reboot):** TEESimulator-RS v6.0.1-282 (replaces TrickyStore-OSS in the `tricky_store` slot) and KOWX712 PIF [INJECT] v4.9 (replaces osm0sis PIF), from the Specter-stack retest. Specter v2.0.0 itself was **not** installed: KSU's security rule needs a physical volume-down press. The pre-swap module dirs are backed up in `/data/local/tmp/pi4-backup-20261215/`.

### 2026-12-15 22:49 UTC: Duck Detector with T.A.K.R. 67

Fresh scan (app force-stopped first). TrickyStore minted new keys for Duck Detector (uid 10170) at 17:49 local under the T.A.K.R. 67 keybox (sha256 `6c70cec8…` confirmed), so the TEE result reflects the new key.

Same four **Danger** cards as the Dec 14 audit, nothing new and nothing cleared:

- **Mount:** 1 critical mount signal.
- **SELinux:** enforcing, but Netlink socket relabels recognize root policy (`ksu`, `ksu_file`, `xposed_data`, `adbroot`, `xposed_file`, `zygisk_file`); a DirtySepolicy-style query allows shell → su.
- **TEE:** "Attestation aligned; local probes need review". **RKP map[3]=Xiaomi** vs OnePlus (`MANUFACTURER_FOR_ATTESTATION` and `ro.product.manufacturer`), unchanged from the pool key. The new keybox did not fix the manufacturer mismatch, because T.A.K.R. 67 itself is a Xiaomi key (see below).
- **Zygisk:** system ptrace evidence detected.

**Where `RKP map[3]` comes from.** It is the keybox, not the phone. Every RKP-provisioned keybox leaf carries a Google _provisioning info_ extension (OID `1.3.6.1.4.1.11129.2.1.30`), a CBOR map; key `3` is the manufacturer of the device the key was pulled from. TrickyStore uses the keybox leaf as the intermediate under each key it mints, so Duck Detector reads that map and compares it with `ro.product.manufacturer`. The earlier `openssl -ext` check missed it because openssl does not know the OID. Decoded:

| Keybox       | 1 (certs issued) | 3 (manufacturer) | 5 (approval)           | 7 (patch)  | 8 (boot state) |
| ------------ | ---------------- | ---------------- | ---------------------- | ---------- | -------------- |
| T.A.K.R. 65  | 64               | **OnePlus**      | NOT_APPROVED           | 2026-11-01 | orange         |
| T.A.K.R. 66  | 1                | **OnePlus**      | APPROVED, class TABLET | 2025-09-01 | orange         |
| T.A.K.R. 67  | 64               | Xiaomi           | NOT_APPROVED           | 2026-05-01 | orange         |
| Old pool key | 64               | Xiaomi           | NOT_APPROVED           | n/a        | n/a            |

So T.A.K.R. 65 or 66 would clear Duck Detector's manufacturer mismatch; 67 (left active) cannot. Key `8 = orange` means every one of these was provisioned on an unlocked-bootloader device, which is visible to anyone who parses the chain. None of this changed the Play Integrity verdict: all three gave Basic only.

### 2026-12-15 23:17 UTC: switched to T.A.K.R. 65 (OnePlus key), Duck Detector again

Swapped the active keybox to **T.A.K.R. 65** (sha256 `1c716e82…`, matches the download; TrickyStore restarted). 65 was chosen over 66 because 66's provisioning info says device class TABLET.

**Duck Detector** (fresh keys for uid 10170 at 18:17 local; scan 18:17:49, 36 s): 4 Danger, 4 Warning, 22 Ready.

- **TEE:** the `RKP map[3]=Xiaomi` mismatch is **gone**. TEE is still Danger, now for a different reason: "StrongBox attestation chain had no intermediate certificate subject containing StrongBox". TrickyStore answers StrongBox key requests with the same TEE keybox (leaf subject `O=TEE`), so a StrongBox chain looks wrong. Fixing it would need a StrongBox keybox, which the public pools do not offer.
- **Mount:** now 2 critical mount signals (was 1): the Android 17 `zygote_next` isolated-service path exposed root-managed mount records.
- **SELinux** and **Zygisk:** unchanged.
- Warnings: ADB enabled, Custom ROM (2 ROM signatures + 1 native symbol trace), Dangerous Apps (platform behaviour mismatch), System Properties (1 signal).

**Play Integrity** (kblack, 23:19 UTC, timestamp 1797376729418): `[MEETS_BASIC_INTEGRITY]`, PLAY_RECOGNIZED, LICENSED. Unchanged.

**Left running:** **T.A.K.R. 65**, leaf expires **2026-12-24 22:56 UTC**. T.A.K.R. 67 is still at `/data/local/tmp/kb_takr67.xml` for a quick swap back.

### 2026-12-15 23:30 UTC: triage of the remaining Duck Detector findings (TAKR 65 state)

Full report exported (`duck_detector_report_CPH2655_20261215_232327.txt`): 4 Danger, 4 Warning, 22 Ready. None is a safe quick fix — each needs a structural change. Environment facts that decide this: **the kernel has no susfs** (`ksu_susfs` absent, not in `/proc/version`; KernelSU-Next 3.4.2 / ksud uapi 5), and **TrickyStore runs `teeBroken=true`** (software keybox for every attestation, StrongBox included).

**Danger (all structural):**

- **Mount** — one real signal: Vector (`zygisk_vector`, JingMatrix Xposed framework) binds its own `dex2oat64` over `/apex/com.android.art/bin/dex2oat64` to inject hooks. The bind is `shared:43` in init's namespace, so its `root=/adb/modules/zygisk_vector/bin/dex2oat64` token shows even in the Android 17 zygote_next isolated view. Clearing it means removing Vector's dex2oat hook (loses Xposed) or hiding the mount with susfs (not in this kernel). KSU "umount modules" won't hide a global apex bind.
- **SELinux** — the app reads KSU/Zygisk/Xposed contexts (`u:r:ksu:s0`, `ksu_file`, `xposed_data`, `adbroot`, `zygisk_file`) from live policy. These are compiled into the KernelSU kernel's sepolicy; only a different kernel removes them.
- **TEE** — "StrongBox chain had no intermediate subject containing StrongBox". TrickyStore forges StrongBox from the TEE keybox (`O=TEE` leaf). Needs a StrongBox keybox, which the public pools don't carry.
- **Zygisk** — system ptrace evidence; inherent to the ReZygisk/Vector ptrace injection method.

**Warning:**

- **ADB Runtime** and **System Properties** are both caused by the active USB-debugging connection (`init.svc.adbd running`, JDWP socket, `persist.sys.usb.config=adb` vs expected `mtp`). They clear when the phone is unplugged with USB debugging off — cannot be cleared while driving the phone over adb.
- **Custom ROM** — reads world-readable LineageOS files (`/system/framework/org.lineageos.*`, `/product/overlay/*lineage_dodge*rro*`, `/system/addon.d`, sepolicy `.cil`) and 15 Lineage binder services. Files need susfs path-hiding; binder services can't be hidden at all.
- **Dangerous Apps** — `getpriority` UID-visibility gap (13 UIDs with no visible package): the detectable side effect of HMA-OSS hiding apps. The hiding itself leaves the trace.

**Bottom line:** the only lever that clears multiple findings (Mount + Custom ROM path hiding) is flashing a **susfs-patched KernelSU-Next kernel**; SELinux needs that kernel's policy too. TEE needs a StrongBox keybox. None affects the Play Integrity verdict, which is Basic regardless.

### 2026-12-15 23:45 UTC: found a matching susfs kernel for dodge

The local `kernelsu_next_patched_*.img` does **not** give susfs — it is a KernelSU-Next **LKM patch of init_boot** (ships `kernelsu.ko`, `KERNEL_SZ 0`, zero susfs strings). susfs is a kernel-source patch and must be compiled into the kernel in **boot.img**.

A prebuilt match exists: **`hot-YUser/OP13_AOSP_KernelSU_SUSFS`** (GitHub). Built from `LineageOS/android_kernel_oneplus_sm8750` branch `lineage-24.0`, for OnePlus 13 dodge/sm8750, Android 17.

- Exact version match: kernel **6.6.144-4k** (same as the device's `6.6.144-4k-g01ee97578159`), **KernelSU-Next** (pershoot `dev-susfs`), **SUSFS v2.4.0** (`simonpunk/susfs4ksu`, `gki-android15-6.6`).
- KMI verified against `lineage-24.0-20261213-nightly-dodge` at 100% symbol coverage (PASS). Not tied to a specific nightly (`CONFIG_MODVERSIONS=y`, no `MODULE_SIG_FORCE`).
- Ships an **AnyKernel3 zip**, not a boot.img — recommended install is recovery sideload, which replaces only the `boot` partition and leaves `init_boot` stock. A boot.img can be repacked from the zip's raw `Image` with magiskboot.
- Matching asset (6.6.144 release `6.6.144-20261213-1743`): `AK3-OP13-lineage-24.0-6.6.144-KernelSU-Next_33764-SUSFS_v2.4.0.zip`. A newer 6.6.164 line also exists but would require the ROM to be on 6.6.164 first.

**Flash outline (device-side, not done here):** back up current boot.img + init_boot; restore **stock init_boot** (the kernel will now provide KSU, so the LKM patch is removed); sideload the AK3 KSUN+susfs zip to `boot`; reboot; install the KSU-Next manager + `susfs4ksu-module`; then configure susfs to hide module mounts and LineageOS paths. Cautions: bootloop risk (keep the stock backup), a custom kernel can weaken hardware attestation (already teeBroken/Basic-only here, so no loss), and susfs addresses Mount + Custom ROM path-hiding, not the SELinux-context or StrongBox findings on its own.

### 2026-12-15 (evening): flashed susfs kernel; manager-version fix; susfs not yet effective vs Duck

**Goal:** add susfs to hide root from Duck Detector. Only Mount (and maybe Custom ROM) is susfs-addressable; TEE (StrongBox/keybox), Zygisk (ptrace) and SELinux(KSU contexts) are not. Play Integrity is Basic regardless.

**Kernel source.** The local `kernelsu_next_patched_*.img` gives no susfs (it is a KSU-Next **LKM init_boot** patch: ships `kernelsu.ko`, `KERNEL_SZ 0`). susfs is a kernel patch and must be in **boot.img**. Used `hot-YUser/OP13_AOSP_KernelSU_SUSFS` release `6.6.144-20261213-1743`, asset `AK3-OP13-lineage-24.0-6.6.144-KernelSU-Next_33764-SUSFS_v2.4.0.zip` — built from the device's exact kernel commit `01ee97578159`, pershoot KSU-Next `dev-susfs`, SUSFS v2.4.0. (The user's own `~/GitHub/oneplus-dodge-kernel` build is the same fork/commit, unbooted/unverified — not used.)

**Flash (slot \_b).** Repacked stock `boot_b` with the AK3 `Image` via magiskboot (`boot_susfs.img`, sha `2784ec04…`). Reviewed by an Opus 5.5 pass: image correct, hand-repack == what AnyKernel3 does, flash boot + stock init_boot together, no vbmeta step (verity already off, `orange`). Flashed `boot_susfs.img` to `boot_b` and stock `init_boot_20261208.img` to `init_boot_b` in one fastboot session; rebooted. Booted fine (no bootloop). All PC artifacts + verified backups in `C:\Users\Yannis Lam\dodge-flash\` (`backup/boot_b-20261215.img` sha `6b0ffb59…`, `backup/init_boot_b-20261215.img` sha `9f147ed1…`).

**Manager-version mismatch (the gotcha).** First boot: KSU granted root but **no modules mounted** (no Zygisk, no TEESimulator daemon, 160 vs 171 mounts). Cause, shown on the KSU-Next manager screen: kernel is **API 7** (`33764-7`) but the installed manager was **API 5** (`33355-5`) — banner _"manager version 5 is too low… upgrade to 7 or higher"_. Fix: installed matching manager `KernelSU_Next_v3.4.2-411-g27f6c02a_33766-release.apk` (API 7, from `KernelSU-Next/KernelSU-Next` CI artifact) over the old one, rebooted. Modules then mounted: zygiskd64, vectord, TEESimulator all up; manager + kernel both API 7; SuSFS v2.4.0 Supported; ReZygisk enabled.

**Results after the fix.**

- **Play Integrity: still Basic** (`MEETS_BASIC_INTEGRITY`, PLAY_RECOGNIZED, LICENSED) — flash did not break attestation.
- **Duck Detector: 5 Danger / 3 Warning** — _worse_ than the pre-flash 4/4:
  - **SELinux improved** — the `ksu`/`ksu_file`/`xposed`/`zygisk` contexts are gone; only `u:r:adbroot:s0` + shell→su remain.
  - **System Properties → Danger (new)** — "modified boot context": the custom boot's kernel version string (`6.6.144-4k`, `build-user@build-host`) is a cross-source drift vs the ROM. Needs susfs **uname/bootconfig spoofing**, not addressed yet.
  - **Mount unchanged** — susfs is not configured to hide anything yet.
  - TEE, Zygisk unchanged.

**Why susfs doesn't yet help Mount.** KSU-Next per-app **`umount_modules` is already true** for Duck (uid 10170), but Duck's Mount probe spawns an **Android 17 zygote_next isolated process** that sees init's original namespace, bypassing per-app `try_umount`. The `zygisk_vector` `dex2oat64` bind (`shared:43`, `root=/adb/modules/zygisk_vector/bin/dex2oat64`) stays visible. Beating that needs susfs **`sus_mount`** (whole-uid, kernel-level), which needs the **`ksu_susfs` binary** — not present. `ksud susfs` only manages the guard LKM; the binary ships with the **susfs4ksu module** (`sidex15/susfs4ksu-module`). Its stable R28 (Jul 2026) predates susfs v2.4.0 and caps the zygote-iso-service umount at susfs ≤2.0.0, so a nightly build may be needed; config error at boot can bootloop. **Not installed — left as the open next step.**

**PIF module.** KOWX712 PIF `v4.9-inject-s`: Spoof Build / Build(Play Store) / Props ON; Provider / Signature / Sdk OFF (correct for a software keybox). WebUI warns **"pif.prop is likely outdated, consider fetching"** — a Fetch would refresh the spoofed fingerprint (good upkeep) but does not fix the boot-context Danger.

**Current device state:** running the susfs kernel (`6.6.144-4k`), KSU-Next API 7 (manager 33766 / kernel 33764), modules + Zygisk + TEESimulator up, Play Integrity Basic, TAKR 65 keybox. susfs supported but unconfigured. Rollback staged at `C:\Users\Yannis Lam\dodge-flash\backup\` (fastboot flash `boot_b` + `init_boot_b` from the two backups).

### 2026-12-15 (evening, cont.): configured susfs mount-hiding; /proc/version spoof blocked by the kernel

Resumed the parked susfs config. Used `ksu_susfs` (universal binary from `sidex15/susfs4ksu-module` R28, `tools/ksu_susfs_arm64`); it reports **susfs v2.4.0 (ABI: sys_reboot)**, matching the kernel.

**Mount — fixed.** The only suspect mount is the `zygisk_vector` dex2oat bind (mountpoint `/apex/com.android.art/bin/dex2oat64`, source `/adb/modules/zygisk_vector/bin/dex2oat64`, `shared:43`). KSU-Next per-app `umount_modules` was already on for Duck (uid 10170) but Duck's Mount probe spawns an isolated zygote process that sees init's namespace, so the bind stayed visible. Fix: `ksu_susfs hide_sus_mnts_for_non_su_procs 1` — KSU-Next auto-tags its own module mounts, so this one toggle hides them from **all non-su processes** (isolated process included). Verified: a non-su `adb shell` went from seeing the dex2oat line to **0**, while root (`/proc/1/mountinfo`) still sees it. `add_sus_mount` was not needed and in fact returns `-ENOTSUPP` on this kernel (see below).

Duck after: **Mount Danger → Info** ("Mount observation coverage is limited"), total **4 Danger / 3 Warning** (was 5/3 right after the flash, 4/4 pre-flash — best state yet). Memory / Native Root / SU / Sui also read Info now. Remaining Dangers: SELinux (`u:r:adbroot:s0` netlink socket), System Properties (boot-context), TEE (software keybox), Zygisk (ptrace).

**Persisted.** `cp ksu_susfs /data/adb/ksu_susfs` + `/data/adb/post-fs-data.d/99-susfs-hide.sh` (runs `hide_sus_mnts_for_non_su_procs 1` each boot). **Reboot-verified**: after a full reboot the non-su shell still sees 0 dex2oat. Play Integrity unaffected (mount hiding doesn't touch attestation).

**System Properties — not fixable on this kernel.** The "modified boot context" tell is in `/proc/version`: `Linux version 6.6.144-4k (build-user@build-host) … #1 SMP PREEMPT Sun Dec 13 … 2026` (generic build host, release missing the `-g01ee97578159` hash; stock, from the backup boot's kernel, is `6.6.144-4k-g01ee97578159 (root@696413c7ae87) …`).

- `set_uname 6.6.144-4k-g01ee97578159 …` **only spoofs the `uname()` syscall, not `/proc/version`** on this build — and it then made `uname -r` disagree with `/proc/version` (a new cross-check inconsistency), so it was **reverted** (`set_uname default default`).
- `add_open_redirect /proc/version <fake>` (the proper fix) returns **`-ENOTSUPP` ("not supported, enable it in kernel")**, same as `add_sus_mount`/`add_sus_path`. Despite `ksud susfs features` listing SUS_MOUNT / SUS_PATH / OPEN_REDIRECT, this pershoot/hot-YUser build only actually wires **`hide_sus_mnts_for_non_su_procs`** and **`set_uname`**. So `/proc/version` can't be spoofed here; System Properties stays Danger until a kernel is built with those susfs ioctls enabled (candidate follow-up: rebuild `~/GitHub/oneplus-dodge-kernel` with them, or file upstream).

**Net device state:** susfs kernel + mount-hiding (persistent), KSU-Next API 7, Play Integrity Basic, TAKR 65 keybox, Duck 4 Danger / 3 Warning. Rollback still staged at `C:\Users\Yannis Lam\dodge-flash\backup\`.

---

## UPDATE — 2026-12-17 02:30 UTC — Keybox auto-refresh recipe (TrickyStore-autofetch v1.4.1)

**Goal:** do not let the **2026-12-24 22:56 UTC** expiry of T.A.K.R. 65 catch us out. TrickyStore-OSS does not refresh `keybox.xml` by itself. `R05P0/TrickyStore-autofetch` v1.4.1 (vetted on 2026-12-14, then removed) can do it. It writes only to `/data/adb/tricky_store/keybox.xml`.

**Source check on 2026-12-17 02:27 UTC:** `https://evoker.qzz.io/key` now serves a **new pool key**, not the old one:

|                     | Old pool key                       | New pool key (2026-12-17)                        |
| ------------------- | ---------------------------------- | ------------------------------------------------ |
| Leaf serial         | `90e5560dc356e8d28f3db490f1ae1f3a` | `74a005e198911d4c36724f7dbb68a9bf`               |
| Leaf notAfter (UTC) | 2026-12-16 06:14:28 (expired)      | **2026-12-20 06:17:38**                          |
| On CRL?             | No                                 | No (1,881 entries)                               |
| Notes               | T.A.K.R. entry 57                  | 4 certs, ECDSA; **not yet tested on the device** |

**Install:** flash the v1.4.1 zip (`TrickyStore-autofetch.zip`, sha256 `5c7046489fd40cca4b88bc465ccf589015226f3f6bfaaa3f830597258132d351`, 47,908 bytes) in the KernelSU-Next manager and reboot. After the first boot, edit `/data/adb/trickystore_autofetch/config.conf`. The module copies this file from its module folder on the first boot; changes to it survive module updates and apply on the next check cycle (no reboot needed):

```shell
SOURCES="custom"
CUSTOM_URL="https://evoker.qzz.io/key"
INTERVAL=3600
AUTO_INSTALL=1
```

- `SOURCES="custom"` replaces the default `SOURCES="ddex yurikey"`. ddex and yurikey are then never tried. In v1.4.1, `custom` means "use `CUSTOM_URL`".
- `INTERVAL=3600` is the minimum allowed value (1 hour).
- `AUTO_INSTALL=1` lets the module write a valid candidate to `keybox.xml` by itself. With `0`, it only notifies and waits for Apply.
- The other defaults stay: `EXPIRY_WARN_DAYS=14` and `RENEW_PIF=1` (PIF renewal runs only in Apply, which this recipe does not use).

**How the loop works (v1.4.1 code):**

1. It runs once after boot, then every hour. Each cycle it checks the active keybox leaf serial against Google's CRL and reads the leaf expiry.
2. A valid, unrevoked keybox is left alone. Warnings start 14 days before expiry, so T.A.K.R. 65 is already in the warning window.
3. It replaces the keybox only after the active key is **revoked or expired**. Autofetch reads the expiry date only (UTC midnight), so it treats T.A.K.R. 65 as expired from **2026-12-24 00:00 UTC** — about 23 hours before the real leaf notAfter (22:56 UTC). The first hourly cycle after that tries `CUSTOM_URL`.
4. A candidate is rejected if it is not a keybox, is on the CRL, is expired, or has the same serial as the active key.
5. With `AUTO_INSTALL=1`, an accepted candidate is copied to `/data/adb/tricky_store/keybox.xml` (the old key is saved to `/data/adb/trickystore_autofetch/keybox.prev.xml`) and a notification is posted. Log: `/data/adb/trickystore_autofetch/autofetch.log`.

**After a refresh — do NOT tap Apply.** The Action → Apply button (or `action.sh apply`) runs `pm clear com.google.android.gms`, `pm clear com.android.vending` and a reboot. That signs you out of Google Play and breaks this log's rule: never `pm clear com.google.android.gms`. With `AUTO_INSTALL=1` the new keybox is already in place without Apply. Instead:

```bash
adb shell su -c "sh /data/adb/modules/playintegrityfix/killpi.sh"
```

Then run one **kblack** check and read the Device Integrity row (`{}` Json view). Do not use SPIC. TrickyStore-OSS reloads `keybox.xml` live, so no reboot is needed.

**Check the setup:**

```bash
adb shell su -c "cat /data/adb/trickystore_autofetch/config.conf"
adb shell su -c "sh /data/adb/modules/trickystore_autofetch/action.sh test-source custom"
adb shell su -c "sh /data/adb/modules/trickystore_autofetch/action.sh check-now"
```

`test-source custom` fetches the URL, checks it and installs nothing. `check-now` runs one status check.

**Limit of this recipe:** the hourly loop only acts when T.A.K.R. 65 is expired or revoked. The single source is the `evoker.qzz.io` pool. On 2026-12-17 its key expires **2026-12-20 06:17 UTC**, so it will be expired by 24 Dec unless the pool rotates again. If the pool has no valid key on 24 Dec, autofetch posts "Keybox refresh failed" and keeps the expired keybox. **Keep a manual T.A.K.R. download as the fallback:** check the T.A.K.R. list before 24 Dec, download in a browser (the captcha cannot be bypassed), and install with the commands in "Backup, install and revert commands" above. The pool key is still a shared public key: it gives Basic only, not Device.
