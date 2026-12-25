# Serving the updater on the web

An analysis, not a plan of record: what parts of Dodge Toolbox could run in a browser, what cannot, and what a
website would cost. Written 2026-12-13 against `main` at `7d3eb9d` and the `dodge` nightly `24.0-20261208`.

The short answer: the browser can do more than expected, because LineageOS already ships a WebUSB flash tool
([flash.lineageos.org](https://flash.lineageos.org/), described in the
[wiki](https://wiki.lineageos.org/web_flash_tools)). But three things stay out of reach: the "exactly one device
attached" guard, the KernelSU-Next patch step, and a download that the page can verify itself. A guide site is cheap
and useful. A full web installer is possible, and weaker than the app.

## What the Toolbox does, and what each part needs

| Step                                      | Needs                                       | Browser can do it?                                              |
| ----------------------------------------- | ------------------------------------------- | --------------------------------------------------------------- |
| Status (build, kernel, slot, adb version) | USB, `adb`                                  | Yes, over WebUSB                                                |
| Pick the build                            | HTTP to the LineageOS API                   | Yes, the API allows any origin (checked below)                  |
| Download and verify                       | 3.19 GB over HTTP, disk, SHA-256            | Partly. No CORS on the mirrors, so a page cannot read the bytes |
| Extract OrangeFox                         | Unzip a file on disk                        | Yes, with a zip library                                         |
| Flash LineageOS Recovery                  | `fastboot flash recovery`                   | Yes                                                             |
| Sideload the ROM                          | `adb sideload` of 3.19 GB                   | Yes, but the slowest and most fragile part                      |
| Switch slot, sideload GApps               | A phone tap, then `adb sideload`            | Yes, with a page prompt for the tap                             |
| First boot                                | `getprop sys.boot_completed` in a loop      | Yes                                                             |
| Flash OrangeFox                           | `fastboot flash recovery`                   | Yes                                                             |
| Patch `init_boot`                         | A person using the KernelSU-Next app        | **No.** No page can run another app's UI                        |
| Pull, check and flash the patched image   | `adb pull`, then `fastboot flash init_boot` | Pull: not in the LineageOS tool. Flash: yes                     |
| Timings, session log, settings file       | Local files                                 | Only in a folder the user picks, Chromium only                  |

## What was checked

- **The LineageOS API allows any origin.** `GET https://download.lineageos.org/api/v2/devices/dodge/builds` with an
  `Origin` header answers `access-control-allow-origin: <that origin>`. A page on any domain can read the build list,
  the file names, sizes and published SHA-256 values. No proxy is needed for this part.
- **The file mirrors do not.** `mirrorbits.lineageos.org/full/dodge/20261208/…` answers `302` to a mirror host
  (`mirrors.ocf.berkeley.edu` on this run), and that host sends no `access-control-allow-origin`. A page cannot
  `fetch()` the zip to hash it. It can only send the user to the file with a normal link. Range requests work (`206`),
  so chunked reading would be possible if a proxy added the header.
- **The nightly zip is 3,190,162,910 bytes** (3.19 GB), and `recovery.img` is 100 MB. Hashing that in a page needs a
  streaming hasher. `crypto.subtle.digest` is one-shot: it wants the whole file in memory, so a 3 GB file needs a
  WASM or JS SHA-256 (`hash-wasm`, `@noble/hashes`) reading the file in slices. That is a few lines of code, but it
  is new code with a new dependency.
- **`adb sideload` works in a browser today.** The LineageOS tool's ADB tab does exactly that: connect, choose a
  `lineage-*.zip`, sideload. It also flashes recovery and images from the Fastboot tab, reads variables, sets the
  active slot and reboots.
- **WebUSB limits are real.** Chromium browsers only (Chrome, Edge, Opera, Brave, Vivaldi). If a local `adb` server
  is running, it already holds the device and the page cannot claim it: the user must run `adb kill-server` first. On
  Windows the device needs a WinUSB-style driver, and on Linux the user needs `udev` rules.

## Options

### A. A guide site (static, no USB)

Pages: the update flow, the manual commands, known issues, the Toolbox download, and a live "newest nightly" panel
built from the API.

- Cost: one small static site, one workflow. GitHub Pages is free and the repo already lives on GitHub.
- Risk: low. It flashes nothing and cannot brick a phone.
- Gain: a single link to send people, always current build info, and pages that search engines can index.
- Limits: it will drift from `docs/update-flow.md` and from the app's step list. Generate the site from this repo's
  docs, or accept the drift and link to the docs instead of copying them.

### B. A web installer (WebUSB)

The Toolbox's step list, in a page, with a big Connect button. Two ways to build it:

1. **Wrap [flash.lineageos.org](https://flash.lineageos.org/)**: link to it, or open its tabs in sequence with the
   right prompts around them. No new USB code. It covers recovery flash, ROM sideload and GApps sideload.
2. **Build it ourselves** on `@yume-chan/adb` (Tango) for ADB and `fastboot.js` for fastboot. Same protocols the
   Toolbox runs, in TypeScript. This is the only way to get the Toolbox's own step text, confirmations and log.

What a pure web version loses:

- **The one-device guard.** The page can only see devices the user picked in the browser's chooser. It cannot count
  the phones plugged into the machine, so "found 2 devices, refusing to flash" cannot be implemented. `fastboot.js`
  gave up on this problem too, which is why its own installer asks the user to unplug everything else.
- **The KernelSU-Next step.** The user must patch `init_boot` inside the phone's manager app, with the KMI set by
  hand. A page can prompt for it, cannot do it. The patched file then has to come back to the PC. The LineageOS tool
  cannot `adb pull`, so the path is a file manager copy over MTP, then the Fastboot tab's "Flash image" on
  `init_boot`.
- **Speed and interruptions.** A 3 GB sideload over WebUSB in a tab is slower than `adb.exe`, and a tab that loses
  the device gives a worse message than a `fastboot` process.
- **Disk.** The page cannot choose where the zip is kept unless the user grants a folder (File System Access API,
  Chromium desktop only). Storing 3 GB in browser storage is not reasonable.

What it gains: nothing to install, no stale `platform-tools` (the known-bad adb 1.0.39 problem disappears), works on
macOS and Linux, and the same page can be the guide in option A.

Risk: this puts a flash one click away on a page that cannot check how many phones are attached. That is the safety
property most worth keeping.

### C. A local agent with a browser UI

Keep `adb` and `fastboot` in Rust. Add `dodge-toolbox --serve`: it listens on `127.0.0.1:PORT`, opens the browser, and
the existing `ui/` talks to it over HTTP and events instead of Tauri IPC.

- Cost: a small local server, a second transport in `bridge.js`, and the same CSP/serving care a web app needs.
- Risk: medium. The flash paths stay native, so the guards stay. The new risk is a local port: bind it to `127.0.0.1`
  only, add a token in the URL, and refuse requests with a foreign `Origin`.
- Gain: the same UI on macOS and Linux, a dev loop without a Tauri build, and a page other tools can link to.
- Limits: it is still an install. It does not solve "no software on my computer".

### D. A hosted service that flashes the user's phone

Reject. The phone would have to be plugged into our server, or the user's machine would run our remote code with USB
access. Both are worse than any option above, and the second is a security hole by design.

|                  | A. Guide     | B. Web installer                       | C. Local agent         |
| ---------------- | ------------ | -------------------------------------- | ---------------------- |
| Install needed   | none         | none                                   | the agent              |
| Browsers         | all          | Chromium only                          | all                    |
| One-device guard | n/a          | **lost**                               | kept                   |
| KernelSU step    | described    | described                              | runs as today          |
| Serve 3 GB       | link only    | via the OS, or a folder the user picks | as today               |
| Effort           | small        | large                                  | medium                 |
| Worst failure    | a wrong link | a flash on the wrong phone             | a local port left open |

## Recommendation

Do A now, then the safe half of B. Keep C as the way to get a real cross-platform app later. Do not build a full
web installer until someone accepts the lost guard in writing.

1. **Phase 0, guide site.** A static site on GitHub Pages: the update flow, the manual flash steps, the Toolbox
   download, and a newest-nightly panel from the API. Reuse `theme.yannislam.org` (the app already pins it) so it
   looks like the app. Add a Pages workflow. No code in `toolbox/` changes.
2. **Phase 1, safe browser tools.** On the same site:
   - "Is a build newer than mine?" from `ro.lineage.version` or from a pasted `adb` log. No USB, no risk.
   - A SHA-256 checker: the user picks a zip already on disk, the page hashes it with a WASM SHA-256 and compares it
     with the API's published value. This also covers the app's "file chosen by hand" path.
   - The step list with the phone-tap prompts, as a checklist the user ticks, with the Toolbox's step text reused.
   - Links into `flash.lineageos.org` for anyone who wants to flash from the browser.
3. **Phase 2, read-only USB.** A "Connect and read" button: state, `ro.lineage.version`, kernel, slot, adb-equivalent
   checks. It removes the two most common support questions ("which build am I on?", "is my cable fine?") without
   touching a partition. Prefer Tango for this rather than a new ADB implementation.
4. **Phase 3, decide.** Either a local agent (option C) for a real cross-platform app, or a web installer for the
   recovery flash and the ROM and GApps sideload only, with `init_boot` left to the app. That split keeps every risky
   write behind the guard.

## What to settle first

- **Domain.** `theme.yannislam.org` suggests the site would sit at `yannislam.org`. Who pays for it, and does the
  theme's licence cover a public site?
- **Chromium only: acceptable?** Firefox and Safari cannot do WebUSB at all. A web installer must say so up front.
- **Is the lost guard acceptable for the recovery flash?** If not, Phase 3 is C only.
- **One source for the steps.** The step text exists in three places: `toolbox/ui/renderer.js`, `docs/update-flow.md`
  and `scripts/update-lineage.ps1`. A site would make it four. Generate the site's steps from one of them, or the
  site will describe an older order of steps within a release or two.

## Out of scope

Hosting builds (LineageOS mirrors already exist), accounts, telemetry, and a hosted flashing service. This is one
device and one maintainer; each of those adds weight without making an update safer.
