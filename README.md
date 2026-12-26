# OnePlus 13 LineageOS Updater (oneplus-dodge-updater)

[![CI](https://github.com/AardeYamz/oneplus-dodge-updater/actions/workflows/ci.yml/badge.svg)](https://github.com/AardeYamz/oneplus-dodge-updater/actions/workflows/ci.yml)
[![Build](https://github.com/AardeYamz/oneplus-dodge-updater/actions/workflows/build.yml/badge.svg)](https://github.com/AardeYamz/oneplus-dodge-updater/actions/workflows/build.yml)
[![codecov](https://codecov.io/gh/AardeYamz/oneplus-dodge-updater/graph/badge.svg)](https://codecov.io/gh/AardeYamz/oneplus-dodge-updater)
[![PowerShell](https://img.shields.io/badge/PowerShell-5391FE?logo=powershell&logoColor=white)](https://learn.microsoft.com/en-us/powershell/)
[![Rust](https://img.shields.io/badge/Rust-Tauri-000000?logo=rust&logoColor=white)](https://tauri.app/)

Keeps a [OnePlus 13](https://en.wikipedia.org/wiki/OnePlus_13) (CPH2655, `dodge`) on the latest LineageOS nightly with MindTheGapps, OrangeFox and KernelSU-Next, from a PowerShell script or **Dodge Toolbox**, a Windows app with one button per step.

> [!WARNING]
> Use at your own risk. This flashes firmware, and a wrong or interrupted flash can leave a phone unbootable or erase its data. It is written for one phone (CPH2655), and there are [open bugs](https://github.com/AardeYamz/oneplus-dodge-updater/issues?q=is%3Aissue+is%3Aopen+label%3Aaudit).

## Architecture

```mermaid
flowchart LR
    api["LineageOS API<br/>and mirrors"] --> data["data root<br/>artifacts/"]
    subgraph repo["oneplus-dodge-updater"]
        ps["scripts/<br/>update-lineage.ps1"]
        app["toolbox/<br/>Tauri app"]
    end
    data --> ps
    data --> app
    ps --> phone["OnePlus 13<br/>adb / fastboot"]
    app --> phone
    theme["yl-theme"] -. "pinned theme" .-> app
    ci["GitHub Actions<br/>ci.yml, build.yml"] --> repo
```

- **Flow:** pick the newest build, confirm, download and verify, sideload LineageOS, switch slot, sideload MindTheGapps, boot once, flash OrangeFox, then patch and flash `init_boot` (replaced by every update). Details in [docs/update-flow.md](docs/update-flow.md).
- **Safety:** flashing is refused unless exactly one device is attached and it matches the configured device (the dodge by default). Downloads are checked against the SHA-256 the ROM API publishes. The Toolbox's command box runs only a short list of `adb`/`fastboot` commands, and flashes only `recovery` and `init_boot`. A same-major update keeps data; back up before a major jump and check the [upgrade guide](https://wiki.lineageos.org/devices/dodge/upgrade/) for wipes.
- **Other devices and ROM sources:** the device codename and allow-lists, ROM build API, ROM zip pattern, version property, image list, `recovery.img` size, and the GApps, OrangeFox, KernelSU-Next and SUSFS sources are settings (Toolbox **Settings** and `.env`). `scripts\update-lineage.ps1` takes the same values as parameters. Defaults stay dodge + LineageOS; the ROM API must return a LineageOS v2 style response (see [docs/update-flow.md](docs/update-flow.md)).
- **Data root:** downloads and `platform-tools\` live in the repo root (gitignored), or wherever `DODGE_DATA_ROOT` in `.env` points (see `.env.example`).
- **Theme:** `build.rs` downloads the theme version (from theme.yannislam.org) pinned in `toolbox/theme.json` and checks each SHA-256. `DODGE_SKIP_THEME=1` skips it for offline compile checks.

## Layout

```
scripts/            update-lineage.ps1, build-toolbox.ps1, shared helpers and their tests
toolbox/            Tauri app: Rust in src/, page in ui/
.claude/skills/     Claude skill for running an update
docs/               update flow, audit findings
.github/            CI, build and Dependabot config
```

## Related repos

| Repo                                                            | Role                |
| --------------------------------------------------------------- | ------------------- |
| [infra-workflows](https://github.com/AardeYamz/infra-workflows) | shared CI workflows |

## Commands

Needs Windows, PowerShell, current [Platform-Tools](https://developer.android.com/tools/releases/platform-tools) on `PATH`, USB debugging and an unlocked bootloader. The Toolbox also needs [Rust](https://rustup.rs) (MSVC).

```powershell
Copy-Item .env.example .env                             # optional: set DODGE_DATA_ROOT and other devices/ROM sources
powershell -File scripts\update-lineage.ps1             # scripted update; -Build yyyyMMdd for a given nightly
Get-Help .\scripts\update-lineage.ps1 -Full             # all source parameters (-Device, -RomApi, -RomPattern, ...)
cd toolbox; cargo run; cd ..                            # Toolbox in dev mode
pwsh scripts\build-toolbox.ps1                          # portable exe (name ends in version + UTC build time); -Fast, -BumpTheme, -Commit <ref>
pwsh scripts\build-toolbox.ps1 -Tag 0.25.0               # a released version (or latest); -ListTags lists them
cargo test --manifest-path toolbox/Cargo.toml           # unit tests
pwsh scripts\test-helpers.ps1                           # script helper tests
pwsh scripts\clean-caches.ps1                           # list Rust build output; -Apply removes it
```

Never run `fastboot -w`, `fastboot erase userdata` or "Format data" unless you mean to wipe the phone.

## How it is built

| Workflow                    | What it does                                                          | Keys                  |
| --------------------------- | --------------------------------------------------------------------- | --------------------- |
| `ci.yml`                    | shared lint, CodeQL and dependency review                             | none                  |
| `build.yml`                 | tests and builds the Toolbox for Windows and Linux, kept as artifacts | none                  |
| `release.yml`               | publishes a release with the Windows exe for each new version         | none (`GITHUB_TOKEN`) |
| `dependabot-auto-merge.yml` | merges Dependabot PRs that pass                                       | none (`GITHUB_TOKEN`) |
| `retry.yml`                 | re-runs a job lost with its runner, through the shared `retry-failed` | none                  |

Shared workflows come from [infra-workflows](https://github.com/AardeYamz/infra-workflows), pinned by SHA. Jobs run on GitHub-hosted runners (the Linux build can use a self-hosted one).

`main` is merged into every open PR a few times a day, from infra-sites with a one-hour GitHub App token; no key for it is stored here. A PR that conflicts gets a comment. Add the `no-sync` label to opt a PR out. Fork and Dependabot PRs are skipped.

## Docs

- [docs/update-flow.md](docs/update-flow.md): the update step by step, using the Toolbox, flashing by hand and known issues.
- [docs/serving-on-the-web.md](docs/serving-on-the-web.md): what of the Toolbox could run in a browser, what cannot, and what a website would cost.
- [docs/play-integrity-guide.md](docs/play-integrity-guide.md): the Play Integrity module stacks for KernelSU-Next, with a section on hiding root from Intune and Microsoft Authenticator.
- [docs/play-integrity-troubleshooting-log.md](docs/play-integrity-troubleshooting-log.md): what was tried on this phone, every measured verdict, and what still fails.
- Script parameters and behaviour: `Get-Help .\scripts\update-lineage.ps1 -Full` (same for `build-toolbox.ps1`).
- [LineageOS dodge wiki](https://wiki.lineageos.org/devices/dodge/): [install](https://wiki.lineageos.org/devices/dodge/install/), [upgrade](https://wiki.lineageos.org/devices/dodge/upgrade/), [nightlies](https://download.lineageos.org/devices/dodge/builds).

## License

[MIT](LICENSE)
