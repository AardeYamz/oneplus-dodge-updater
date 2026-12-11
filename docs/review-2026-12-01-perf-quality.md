# Performance and code quality review, 2026-12-01

Review of `main` at `d954392`, plus the fixes made in the same PR. Fixed items are ticked and were changed in this PR; open items are the work list, one GitHub issue each (see [Filing](#filing)).

Re-checked on 2026-12-11 against `main` at `36b9b81` (the "stuck flash" and build-picker change): `main` was merged into the branch, its new functions moved into the split modules, every open item below still stands, and the line numbers were updated.

Scope read: all of `toolbox/src/`, `toolbox/build.rs`, `toolbox/Cargo.toml`, `toolbox/ui/`, `toolbox/tauri.conf.json`, `.github/workflows/*`, `scripts/*.ps1`, `docs/`. This review does not repeat the open items of the older audit (M5, M6, M7, L1 to L13; its doc was removed from `main`); where an item here touches one of those it says so.

## What was run, and what was not

Run on Linux x86_64 with rustc 1.100.1:

- `cargo test` over the real sources, 19 tests: `parse` (10), `fetch` (2, moved from `toolbox.rs`), `util` (3, new), `hash` (1, new), `toolbox` (1, `only_one_step_runs_at_a_time`, new in `main`), `measure` (2, the benchmarks below). All pass.
- `cargo clippy --all-targets`: one warning left, in `parse.rs` (see Q10). Nothing from the new modules.
- The two benchmarks below, release profile.

Not run, and why:

- **No `cargo test` on `toolbox/` itself.** It needs the WebKitGTK dev packages (Linux) or the Windows SDK, and this machine has neither. Instead every module except `main.rs` and `build.rs` was compiled and tested through a scratch crate that includes the real files with `#[path]` and a stand-in `tauri` crate (`AppHandle: Clone` plus `Emitter::emit`). `main.rs` changed by three lines (the `mod` list); its use of the Tauri API is unchanged. `build.rs` is not covered by that crate, but its new one-liner `hash::hex(Sha256::digest(data).as_slice())` is the same call shape the `hash` test runs against the sha2 version the build dependencies resolve to.
- **No Windows machine, no phone, no WebView.** Nothing here was flashed, and the per-event cost of a DOM append in WebView2 is not measured (only the number of events).
- **No PowerShell.** `scripts/file-review-issues.ps1` was not executed; it prints what it would file unless `-Apply` is passed.

## Summary

| Area | Fixed in this PR | Open |
| --- | --- | --- |
| Performance | P1 to P4 | P5, P6 |
| Code quality | Q1 to Q5 | Q6 to Q11 |
| Structure | S1 | S2, S3 |

## Performance

### P1. One IPC log event per 8 KiB of child output

- [x] Location: `toolbox/src/toolbox/proc.rs` (`run`); was `toolbox/src/toolbox.rs:207`.
- What was wrong: the collector called `log` for every chunk it read, and a chunk was one 8 KiB pipe read. Each call is a JSON serialization, an IPC hop to the page, a new `<span>`, and a forced `scrollTop = scrollHeight` in `renderer.js`. A step that prints continuously paid that thousands of times.
- Fix: output is now coalesced, one `log` event per 16 KiB or 50 ms, with whatever is left flushed when the child exits. The text is identical, only the event boundaries moved.
- Measured (release, child is `yes a | head -c N`, counting `emit("log")` calls): 256 KiB of output → **5 events** instead of 32; 2 MiB → **43** instead of 256.
- Verify: `cargo test --release measure -- --nocapture` in a scratch crate, or the log pane during a sideload (same text, fewer nodes).

### P2. A `String` allocation per byte when hex-encoding a digest

- [x] Location: `toolbox/src/hash.rs` (new); was `toolbox/src/toolbox.rs:670` and duplicated at `toolbox/build.rs:35`.
- What was wrong: `h.finalize().iter().map(|b| format!("{b:02x}")).collect()` allocates 32 short Strings per hash. `sha256` runs for every downloaded file, before every flash, and twice per build in `build.rs` (three theme files plus icons).
- Fix: one `hash.rs` with a hex lookup table and a preallocated output String, included by the app and by `build.rs` (`#[path]`), so the two copies cannot drift.
- Measured (release, 500,000 digests of the same 32 bytes): **943 ms → 37.6 ms, 25×**. The win is in allocation, not in hashing speed, so the end-to-end gain on a 3 GB image is small; it is free to take.

### P3. 8 KiB reads from a child's pipes

- [x] Location: `toolbox/src/toolbox/proc.rs:22` (`READ_BUF`).
- What was wrong: every read allocated a `Vec`, sent it over an mpsc channel, and was decoded separately, for at most 8 KiB each time.
- Fix: 64 KiB reads: 8× fewer read syscalls, channel sends, allocations and UTF-8 boundaries per byte of output. The collector's `out` String is preallocated from the chunk instead of growing byte slice by byte slice.

### P4. `device_state()` asked fastboot even when adb had already answered

- [x] Location: `toolbox/src/toolbox/device.rs` (`device_state`).
- What was wrong: it always spawned `adb devices` **and** `fastboot devices`, then threw the fastboot answer away whenever adb listed a device. Every wait loop (`wait_for`, `wait_boot`, 3 s apart) and every `step` that reads the state paid for two processes.
- Fix: fastboot is only asked when adb reports no device, which is the only case its answer is used. One process spawn fewer per poll; the result is unchanged.

### P5. The log pane grows without bound

- [ ] Location: `toolbox/ui/renderer.js:59-65` (`log`), `toolbox/ui/index.html:57` (`pre`).
- What is wrong: every event appends a `<span>` and scrolls to the bottom; nothing is ever removed. P1 makes this much cheaper, but a long session (or one stuck `adb logcat -d` on a big buffer) still accumulates nodes and layout work, and `#log` keeps the whole transcript in memory.
- Fix: keep the last N nodes (for example 5,000) and insert one visible "... earlier output dropped ..." line when trimming starts. Not done in this PR: the log is the evidence of a flash, so trimming needs to be visible and deliberate rather than silent, and the right N needs a measurement in WebView2 (see P1's note that DOM cost is unmeasured).
- Verify: run a step that prints 20,000 lines and check the pane stays responsive and says that earlier output was dropped.

### P6. `ureq` is compiled twice for every build

- [ ] Location: `toolbox/Cargo.toml:26` (`[build-dependencies] ureq`), next to the same crate at `:19` and `:22`.
- What is wrong: build scripts are host programs, so their dependencies are separate build units. `ureq` (with rustls) is compiled once for `build.rs` and once for the app, and `resvg`, `ico` and `tauri-build` are compiled for the build script only. This is build time, not runtime, and the CI job is capped at 30 minutes.
- Fix: measure first with `cargo build --timings`. If the theme fetch and icon render dominate, move them into an `xtask` binary that runs before the build instead of a build script (and keep the SHA-256 pinning exactly as it is).
- Verify: `cargo build --timings` before and after; compare the build-script segment.

### Considered and left alone

- `sha256` re-reads a multi-GB image before every flash (`verified_image`) as well as after download. That is intentional: the whole point is to check the bytes that are about to be written, not the ones that were checked minutes ago.
- Settings are read through a mutex with a `String` clone per key (`Toolbox::s`). There are a handful of calls per step; not worth a cache that could go stale mid-update.

## Code quality

### Q1. One 774-line module owned settings, processes, devices, network and every step

- [x] Location: was `toolbox/src/toolbox.rs` (774 lines), now `toolbox/src/toolbox/`.
- Fix: split by responsibility. See S1 for the map. Every function was moved, not rewritten, except where an item below says otherwise; no step, guard, hash or parser changed behaviour.

### Q2. `must()` threw away the child's output

- [x] Location: `toolbox/src/toolbox/proc.rs` (`must`); was `toolbox/src/toolbox.rs:694`.
- What was wrong: a failed `fastboot flash` surfaced as `Command failed (exit 1).` The explanation was in the log at the other end of the window, not in the step's red line, and for `custom()` it was the only message.
- Fix: the error now names the exit code and the last non-empty output line: `Command failed (exit 1). Last output: FAILED (remote: 'Flashing is not allowed for Critical Partitions')`. Quiet (`true`) callers are unaffected, since their failure text comes from the same `out` they already inspect.

### Q3. Ten `Mutex::lock().unwrap()` calls

- [x] Location: `toolbox/src/util.rs` (`lock`), used in `proc`, `settings`, `builds`, `steps`.
- What was wrong: a poisoned lock (any thread panicking while holding it) turned into a panic in the next step. With `panic = "abort"` in the release profile (Q6) that ends the process instead of failing one step.
- Fix: one `util::lock` that recovers the inner value and is used everywhere.

### Q4. Magic numbers for flags and buffers

- [x] Location: `toolbox/src/toolbox/proc.rs:20-29`, `toolbox/src/toolbox/ui.rs:12`, `toolbox/src/toolbox/fetch.rs:16-17`.
- Fix: `CREATE_NO_WINDOW`, `DETACHED_PROCESS`, `POLL`, `READ_BUF`, `LOG_FLUSH`, `LOG_FLUSH_BYTES`, `PIPE_DRAIN`, `HASH_BUF`, `COPY_BUF` and `RECOVERY_SIZE` are named and commented. `0x0800_0000` / `0x0000_0008` no longer appear bare.

### Q5. The hex encoder and hash printing were duplicated

- [x] Location: `toolbox/src/hash.rs`, `toolbox/build.rs:11-13`.
- Fix: one file, included by both, so the app and the build script cannot spell a digest differently. `build.rs`'s local `sha256` is now two lines over that shared function.

### Q6. `panic = "abort"` in the release profile

- [ ] Location: `toolbox/Cargo.toml:36` (`[profile.release] panic = "abort"`), `toolbox/src/main.rs:24` (`unwrap_or_else` on the `spawn_blocking` result).
- What is wrong: any panic, including one on the worker thread that runs a step, aborts the app with no message and no chance to say "the last step failed, the phone is mid-flash". It also makes the `JoinError` branch in `main.rs` dead code in release builds, which hides the intent of that code.
- Fix: `panic = "unwind"` for the release profile (on MSVC the size cost is negligible next to WebView2), so a panicking step becomes `{ ok: false, error: ... }` and the user is told where it stopped. If `abort` is a deliberate size choice, say so in a comment next to it, because the code in `main.rs` reads as if panics are caught.
- Verify: force a panic in a step (`debug_assert!(false)` behind a test flag) and check the window stays open with an error.

### Q7. `Value` used as the internal build record

- [ ] Location: `toolbox/src/toolbox/builds.rs` (`latest` returns `Value`), `toolbox/src/toolbox/steps.rs` (`pick_build` re-reads `t["major"]`, `t["size"]`).
- What is wrong: `latest` builds a JSON object, stores a `Target` beside it, and `pick_build` then indexes that same JSON by string to get values it just produced. A typo in a key is a runtime empty string, not a compile error, and `size` silently becomes `null`.
- Fix: a small `struct Build { filename: String, size: u64, major: String }` returned by `latest` and mapped to JSON once, at the edge (`step`), the way `Release` already is.
- Verify: `cargo check` after the change; `pickBuild` with no device returns the same object as before.

### Q8. `describeBuild` indexes a regex match without a guard

- [ ] Location: `toolbox/ui/renderer.js:187`.
- What is wrong: `b.filename.match(/lineage-([\d.]+-\d{8})/)[1]` throws `TypeError: Cannot read properties of null` if the API ever returns a filename that `parse::lineage_version` accepted but this regex does not (the two patterns are not the same). That is an uncaught error in a click handler, so the click does nothing and nothing is logged.
- Fix: `const m = b.filename.match(...); if (m) ...`, and let the UI show the build without the "Already on this build" hint.
- Verify: call `describeBuild({ filename: 'lineage-24.0-nightly-dodge.zip', size: 1, current: '' })` in the console.

### Q9. Windows-only default paths in a cross-platform crate

- [ ] Location: `toolbox/src/toolbox/settings.rs:33-34` (`"gapps": r"artifacts\mindthegapps\..."`, `"foxZip": r"artifacts\orangefox\..."`), `toolbox/src/toolbox/proc.rs` (`if cfg!(windows) { exe } else { name }`).
- What is wrong: the crate builds and runs on Linux (`build.yml` builds both; the README says the Toolbox needs Windows), where a `\` is an ordinary character in a filename. The two defaults then resolve to a literal `artifacts\orangefox\OrangeFox-...zip` in the data root, and the step fails with "Missing ..." pointing at a path the user never typed.
- Fix: build the defaults with `Path::new("artifacts").join("mindthegapps").join(...)`, which uses the platform separator, or state plainly in the README that only Windows is supported and make the non-Windows build a compile-only gate.
- Verify: on Linux, `cargo run` and read the two settings fields.

### Q10. Nothing runs clippy, and one warning is already there

- [ ] Location: `.github/workflows/build.yml:54-56`; warning at `toolbox/src/parse.rs:206` (`[b'"', b'\'']` can be `b"\"'"`).
- What is wrong: `cargo test` and `cargo build` are the only Rust gates, so clippy findings accumulate unnoticed. Today there is exactly one, and it is cosmetic.
- Fix: add `cargo clippy --manifest-path toolbox/Cargo.toml --all-targets -- -D warnings` to `build.yml` and fix the one warning first. (`M7` in the older audit asks for `--locked` on the same three commands; do both together.)
- Verify: the new step fails on a deliberately introduced warning.

### Q11. The step-name contract is a hand-kept string list

- [ ] Location: `toolbox/src/toolbox/mod.rs:100-135` (`step`), `toolbox/ui/renderer.js:6-15` (`STEPS`).
- What is wrong: 15 ids exist as a `match` on strings in Rust, and 10 of them as `id` values in the page (the rest are buttons). A typo in `renderer.js` produces "Unknown step: x" only when the user clicks that step, which after a refactor is exactly the kind of thing that ships.
- Fix: one `const STEPS: [&str; 15]` in Rust with a unit test that every entry is matched by `step` (call it with each name and assert the error is not "Unknown step"), and a comment in `renderer.js` pointing at it.
- Verify: add a bogus id to the Rust list and see the test fail.

## Structure

### S1. The module split

- [x] What changed: `toolbox/src/toolbox.rs` (774 lines) became one module per concern. Behaviour-preserving: the same functions, the same order of operations, the same events.

| File | Lines | Role |
| --- | --- | --- |
| `src/main.rs` | 78 | Tauri commands and window setup (only the `mod` list changed) |
| `src/toolbox/mod.rs` | 117 | `Toolbox` state, settings accessors, `step` dispatcher |
| `src/toolbox/settings.rs` | 102 | `.env`, `settings.json`, data root and artifact paths |
| `src/toolbox/proc.rs` | 181 | adb/fastboot runner, cancel, `must` |
| `src/toolbox/device.rs` | 83 | device state, the dodge guard, waits |
| `src/toolbox/fetch.rs` | 180 | verified downloads, hashing, unzip (+ its tests) |
| `src/toolbox/builds.rs` | 39 | the LineageOS API call and `Target` |
| `src/toolbox/steps.rs` | 185 | the 14 steps, one function each |
| `src/toolbox/ui.rs` | 41 | `log`/`progress` events, open folder, run script |
| `src/util.rs` | 89 | `R`, `lock`, path helpers, the UTF-8 chunk decoder (+ tests) |
| `src/hash.rs` | 30 | hex encoder (+ test) |
| `src/parse.rs` | 370 | parsers, unchanged |

The largest source file is now 185 lines instead of 774, and no module needs to know how another one talks to the phone: `steps` asks `device`/`fetch`/`builds`, and only `proc` spawns processes.

### S2. `custom()` is the most safety-sensitive function in the crate

- [ ] Location: `toolbox/src/toolbox/steps.rs` (`custom`), `toolbox/src/parse.rs` (`check_custom`).
- Why: it is the only path where a user-supplied command line reaches `adb`/`fastboot`, and it is the one place where a mistake is both easy and destructive. It is now 15 lines inside a 185-line file, next to 13 steps that have nothing to do with it.
- Fix: move it to `src/toolbox/custom.rs` with the guard call and a doc comment listing every allowed form, so a change to the allowlist is reviewed next to the code that runs it.
- Verify: `check_custom`'s existing test still covers the allowlist; the move should not change any line of it.

### S3. The step list exists in three places

- [ ] Location: `toolbox/ui/renderer.js:6-18` (`STEPS`), `toolbox/src/toolbox/mod.rs` (`step`), `docs/update-flow.md` (the step table), `scripts/update-lineage.ps1`.
- Why: adding or reordering a step means editing four places, and the docs table is prose that no test reads. Q11 covers the Rust/page pair; the docs table drifts silently.
- Fix: keep `docs/update-flow.md` as the narrative and give it one table generated from the `STEPS` list, or at least a line at the top saying the page is the source of truth for the ordering.
- Verify: compare the table with `renderer.js` after the next step change.

## Filing

Each open finding above is one section beginning `### <id>. <title>`, which is what `scripts/file-review-issues.ps1` reads:

```powershell
pwsh scripts\file-review-issues.ps1            # dry run: lists the issues it would open
pwsh scripts\file-review-issues.ps1 -Apply     # needs an authenticated gh (gh auth login)
```

Fixed items are skipped, so the script can be re-run after more findings are ticked. The issues get the `audit` label, the same one the README's "open bugs" link filters on.
