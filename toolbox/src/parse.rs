// Small text parsers for adb/fastboot output, build filenames and the custom command line.
// Those ported from the Electron version note the regex they mirror; no regex engine is pulled in.

use serde_json::Value;

/// `adb devices`: the state of the first attached device. Was `/^\S+\t(\w+)\s*$/m`.
pub fn adb_state(out: &str) -> Option<String> {
    out.lines().find_map(|line| {
        let (serial, state) = line.trim_end().split_once('\t')?;
        let ok = !serial.is_empty()
            && !serial.chars().any(char::is_whitespace)
            && !state.is_empty()
            && state.chars().all(|c| c.is_alphanumeric() || c == '_');
        ok.then(|| state.to_string())
    })
}

/// `fastboot devices`: is a device listed in fastboot mode? Was `/^\S+\s+fastboot\s*$/m`.
pub fn is_fastboot(out: &str) -> bool {
    out.lines().any(|line| {
        let starts_clean = !line.starts_with(char::is_whitespace);
        let mut t = line.split_whitespace();
        starts_clean && t.next().is_some() && t.next() == Some("fastboot") && t.next().is_none()
    })
}

/// `adb --version`: "Version 36.0.0-13206524". Was `/Version [\d.]+-?\S*/`.
pub fn adb_version(out: &str) -> Option<String> {
    out.match_indices("Version ").find_map(|(i, _)| {
        let rest = &out[i + 8..];
        if !rest.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
            return None;
        }
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        Some(format!("Version {}", &rest[..end]))
    })
}

/// A build date as the picker sends it: exactly eight digits (yyyyMMdd). Anything else never reaches the API.
pub fn valid_build_date(build: &str) -> bool {
    build.len() == 8 && build.bytes().all(|b| b.is_ascii_digit())
}

/// True when the phone already reports this build: `current` (the ROM's version property) contains "<version>-<date>",
/// the same test scripts/update-lineage.ps1 uses. An empty value or a bad date is never "installed".
pub fn already_installed(current: &str, version: &str, date: &str) -> bool {
    !current.is_empty() && !version.is_empty() && valid_build_date(date) && current.contains(&format!("{version}-{date}"))
}

/// True when the installed version string is in the same major release as `version` ("23.0" and "23.0-2026...").
/// The major number must be a whole alphanumeric token of `current`, so 24 does not match 124 or 2.4.
pub fn major_matches(current: &str, version: &str) -> bool {
    let major = version.split('.').next().unwrap_or_default();
    !major.is_empty() && current.split(|c: char| !c.is_ascii_alphanumeric()).any(|part| part == major)
}

/// One piece of a ROM zip pattern: literal text, `*` (any characters), `{version}` (15 or 15.0), `{date}` (yyyyMMdd)
/// or `{device}` (the device codename).
#[derive(Clone, Copy)]
enum Pat {
    Lit(char),
    Any,
    Version,
    Date,
    Device,
}

fn pattern_tokens(pattern: &str) -> Vec<Pat> {
    let mut out = Vec::new();
    let mut rest = pattern;
    while let Some(c) = rest.chars().next() {
        if let Some(r) = rest.strip_prefix("{version}") {
            out.push(Pat::Version);
            rest = r;
        } else if let Some(r) = rest.strip_prefix("{date}") {
            out.push(Pat::Date);
            rest = r;
        } else if let Some(r) = rest.strip_prefix("{device}") {
            out.push(Pat::Device);
            rest = r;
        } else if c == '*' {
            out.push(Pat::Any);
            rest = &rest[1..];
        } else {
            out.push(Pat::Lit(c));
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

/// Matches `tokens` against `text` and returns the captured (version, date); either is empty when the pattern has no
/// such token. `*` backtracks, so later literals and tokens can still match.
fn match_tokens(tokens: &[Pat], text: &str, device: &str) -> Option<(String, String)> {
    let Some((tok, rest)) = tokens.split_first() else {
        return text.is_empty().then(|| (String::new(), String::new()));
    };
    match *tok {
        Pat::Lit(c) => {
            let tail = text.strip_prefix(c)?;
            match_tokens(rest, tail, device)
        }
        Pat::Device => {
            let tail = text.strip_prefix(device)?;
            match_tokens(rest, tail, device)
        }
        Pat::Any => (0..=text.len())
            .filter(|&i| text.is_char_boundary(i))
            .find_map(|i| match_tokens(rest, &text[i..], device)),
        Pat::Date => {
            let head = text.get(..8)?;
            if !head.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let (version, _) = match_tokens(rest, &text[8..], device)?;
            Some((version, head.to_string()))
        }
        Pat::Version => {
            let digits = text.bytes().take_while(u8::is_ascii_digit).count();
            if digits == 0 {
                return None;
            }
            // Longest first: all leading digits plus a ".digits" minor when there is one, then shorter digit runs.
            let mut ends = Vec::new();
            if let Some(minor) = text[digits..].strip_prefix('.') {
                let m = minor.bytes().take_while(u8::is_ascii_digit).count();
                if m > 0 {
                    ends.push(digits + 1 + m);
                }
            }
            ends.extend((1..=digits).rev());
            ends.into_iter().find_map(|end| {
                let (_, date) = match_tokens(rest, &text[end..], device)?;
                Some((text[..end].to_string(), date))
            })
        }
    }
}

/// A plain file name (letters, digits, `.`, `_`, `-`): no folder separators.
fn plain_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// The (version, date) in a ROM zip name that matches `pattern`, e.g. `lineage-{version}-{date}-*-signed.zip`.
/// Only plain file names match (`plain_name`), so a matched name cannot leave its folder.
pub fn rom_version(pattern: &str, filename: &str, device: &str) -> Option<(String, String)> {
    if !plain_name(filename) {
        return None;
    }
    let (version, date) = match_tokens(&pattern_tokens(pattern), filename, device)?;
    (!version.is_empty() && valid_build_date(&date)).then_some((version, date))
}

/// A comma or whitespace separated setting value, without empty items.
pub fn list(value: &str) -> Vec<String> {
    value.split(|c: char| c == ',' || c.is_whitespace()).filter(|s| !s.is_empty()).map(str::to_string).collect()
}

/// The kernel version part of a KernelSU KMI: "android15-6.6" -> "6.6".
pub fn kmi_version(kmi: &str) -> &str {
    let k = kmi.trim();
    k.rsplit_once('-').map_or(k, |(_, v)| v)
}

/// A patched-image glob that is safe inside an adb shell argument: plain file name characters and `*` only.
pub fn safe_glob(pattern: &str) -> bool {
    !pattern.is_empty() && pattern.bytes().all(|b| b.is_ascii_alphanumeric() || b"._*-".contains(&b))
}

/// A plain token (letters, digits, `.`, `_`, `-`): safe as one `adb shell` argument.
pub fn safe_token(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// The APK path from `adb shell pm path <pkg>` (`package:/data/app/.../base.apk`). None when no path is listed.
pub fn apk_path(out: &str) -> Option<String> {
    out.lines().find_map(|l| l.trim().strip_prefix("package:").map(str::to_string)).filter(|p| p.starts_with('/'))
}

/// Where the manager APK keeps `ksud`: `lib/<abi>/libksud.so`, with any single ABI folder as a fallback.
pub fn ksud_entry(names: &[String], abi: &str) -> Option<String> {
    let exact = format!("lib/{abi}/libksud.so");
    names.iter().find(|n| n.as_str() == exact.as_str()).or_else(|| {
        names.iter().find(|n| {
            n.strip_prefix("lib/")
                .and_then(|r| r.strip_suffix("/libksud.so"))
                .is_some_and(|a| !a.is_empty() && !a.contains('/'))
        })
    }).cloned()
}

/// The name ksud writes the patched image under: `pattern` with every `*` replaced by the build date.
pub fn patched_name(pattern: &str, date: &str) -> String {
    pattern.replace('*', date)
}

/// Splits a command line on whitespace, keeping "quoted parts" together and dropping their quotes.
/// Was `line.match(/"[^"]*"|\S+/g).map((s) => s.replace(/^"|"$/g, ''))`.
pub fn split_line(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = line;
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            return out;
        }
        let quoted = rest.strip_prefix('"').and_then(|r| r.find('"')).map(|j| j + 2);
        let end = quoted.unwrap_or_else(|| rest.find(char::is_whitespace).unwrap_or(rest.len()));
        let tok = &rest[..end];
        let tok = tok.strip_prefix('"').unwrap_or(tok);
        out.push(tok.strip_suffix('"').unwrap_or(tok).to_string());
        rest = &rest[end..];
    }
}

/// The command box takes only the commands listed here. A list of blocked words cannot keep up with every way to wipe
/// or brick a phone (`flash userdata`, `-w`, `flashing lock`, `shell rm`), so anything not listed is refused.
/// Returns true when the command flashes, so the caller must check the device first.
pub fn check_custom(tool: &str, args: &[String]) -> Result<bool, String> {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    // A value the user chooses must not be read as an option.
    let value = |s: &str| !s.is_empty() && !s.starts_with('-');
    let name = |s: &str| value(s) && s.chars().all(|c| c.is_ascii_alphanumeric() || "._:-".contains(c));
    let on_sdcard = |s: &str| s.starts_with("/sdcard/") && !s.split('/').any(|part| part == "..");
    let ok = match (tool, a.as_slice()) {
        ("adb", ["devices"] | ["devices", "-l"] | ["version"] | ["--version"] | ["get-state"] | ["get-serialno"]) => true,
        ("adb", ["logcat", "-d"] | ["reboot"]) => true,
        ("adb", ["reboot", "bootloader" | "recovery" | "sideload" | "sideload-auto-reboot" | "fastboot"]) => true,
        // `adb shell` joins its arguments into a shell line, so each one is checked for shell characters.
        ("adb", ["shell", "getprop"] | ["shell", "uname"] | ["shell", "uname", "-a" | "-r"]) => true,
        ("adb", ["shell", "getprop", prop]) => name(prop),
        ("adb", ["push", from, to]) => value(from) && on_sdcard(to),
        ("adb", ["pull", from]) => value(from),
        ("adb", ["pull", from, to]) => value(from) && value(to),
        ("adb", ["install", apk] | ["install", "-r", apk] | ["sideload", apk]) => value(apk),
        ("fastboot", ["devices"] | ["devices", "-l"] | ["--version"] | ["reboot"]) => true,
        ("fastboot", ["reboot", "bootloader" | "recovery" | "fastboot"]) => true,
        ("fastboot", ["getvar", var]) => name(var),
        ("fastboot", ["flash", "recovery" | "init_boot", image]) if value(image) => return Ok(true),
        _ => false,
    };
    if ok {
        return Ok(false);
    }
    Err("Not allowed here. Allowed: adb devices, version, get-state, get-serialno, logcat -d, reboot, shell getprop, shell uname, \
         push <file> /sdcard/..., pull, install, sideload; fastboot devices, getvar, reboot, flash recovery|init_boot <image>."
        .into())
}

/// Whether `adb sideload` finished. Its exit code is not enough: it can be non-zero after a good install. Accepted: the
/// "Total xfer" line, or the stop the LineageOS wiki calls normal (47% or later, "failed to read command: Success").
pub fn sideload_ok(out: &str) -> bool {
    if out.contains("Total xfer:") {
        return true;
    }
    let percent = out.rmatch_indices("(~").find_map(|(i, _)| out[i + 2..].split_once("%)")?.0.parse::<u32>().ok());
    let benign = ["Success", "No error", "Undefined error: 0"]
        .iter()
        .any(|e| out.contains(&format!("failed to read command: {e}")));
    benign && percent.is_some_and(|p| p >= 47)
}

/// One downloadable file of a build, as published by the LineageOS API.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteFile {
    pub filename: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

/// A nightly with every file the update downloads, each with its published SHA-256.
#[derive(Clone, Debug)]
pub struct Release {
    pub rom: RemoteFile,
    pub images: Vec<RemoteFile>, // in the order of IMAGES
}

/// Picks the newest build (or the one dated `date`, yyyyMMdd) from a LineageOS-style build API response.
/// `pattern` and `device` identify the ROM zip (`rom_version`); `images` are the other files each build must publish.
pub fn pick_release(builds: &Value, date: &str, pattern: &str, device: &str, images: &[String]) -> Result<Release, String> {
    let file = |f: &Value| {
        let s = |k: &str| f[k].as_str().unwrap_or_default().to_string();
        let r = RemoteFile { filename: s("filename"), url: s("url"), sha256: s("sha256").to_lowercase(), size: f["size"].as_u64().unwrap_or(0) };
        let hashed = r.sha256.len() == 64 && r.sha256.bytes().all(|b| b.is_ascii_hexdigit());
        (hashed && !r.url.is_empty()).then_some(r)
    };
    let mut list: Vec<&Value> = builds.as_array().map(|a| a.iter().collect()).unwrap_or_default();
    list.sort_by_key(|b| std::cmp::Reverse(b["datetime"].as_u64().unwrap_or(0)));
    for b in list {
        let files = b["files"].as_array().map(Vec::as_slice).unwrap_or_default();
        let Some(rom) = files.iter().find(|f| {
            f["filename"]
                .as_str()
                .and_then(|n| rom_version(pattern, n, device))
                .is_some_and(|(_, d)| date.is_empty() || d == date)
        }) else {
            continue;
        };
        let rom = file(rom).ok_or("The API lists no usable SHA-256 for the ROM zip.")?;
        let images = images
            .iter()
            .map(|want| {
                if !plain_name(want) {
                    return Err(format!("'{want}' is not a plain image file name."));
                }
                files
                    .iter()
                    .find(|f| f["filename"].as_str() == Some(want.as_str()))
                    .and_then(file)
                    .ok_or_else(|| format!("The API lists no usable SHA-256 for {want}."))
            })
            .collect::<Result<Vec<_>, _>>()?;
        return Ok(Release { rom, images });
    }
    Err("Build not found in the API response.".into())
}

/// Every build the API lists, newest first, as (yyyyMMdd, ROM filename, size).
pub fn list_builds(builds: &Value, pattern: &str, device: &str) -> Vec<(String, String, u64)> {
    let mut list: Vec<&Value> = builds.as_array().map(|a| a.iter().collect()).unwrap_or_default();
    list.sort_by_key(|b| std::cmp::Reverse(b["datetime"].as_u64().unwrap_or(0)));
    list.iter()
        .filter_map(|b| {
            b["files"].as_array()?.iter().find_map(|f| {
                let name = f["filename"].as_str()?;
                let (_, date) = rom_version(pattern, name, device)?;
                Some((date, name.to_string(), f["size"].as_u64().unwrap_or(0)))
            })
        })
        .collect()
}

/// The kernel's "vermagic=6.6.x-..." string in a boot image (up to 40 bytes, stops at NUL). Was `/vermagic=[^\x00]{0,40}/`.
pub fn vermagic(data: &[u8]) -> Option<String> {
    let i = data.windows(9).position(|w| w == b"vermagic=")?;
    let tail = &data[i..];
    let n = tail[9..].iter().take(40).take_while(|&&b| b != 0).count();
    Some(tail[..9 + n].iter().map(|&b| b as char).collect()) // latin1, like the JS version
}

/// A boot image (or bare kernel Image) built with susfs: the compiled kernel keeps "susfs" in its strings, so a
/// stock boot image never matches. Used to refuse flashing a boot.img that is not actually a susfs kernel.
pub fn has_susfs(data: &[u8]) -> bool {
    data.windows(5).any(|w| w == b"susfs")
}

/// `uname -r` like `6.6.164-4k-g2d6daf0b0524`: the kernel version and the source commit.
pub fn kernel_release(uname: &str) -> Option<(String, String)> {
    let mut parts = uname.trim().split('-');
    let version = parts.next().filter(|v| v.starts_with(|c: char| c.is_ascii_digit()))?;
    let commit = parts.filter_map(|p| p.strip_prefix('g')).find(|c| c.len() >= 7 && c.bytes().all(|b| b.is_ascii_hexdigit()))?;
    Some((version.to_string(), commit.to_string()))
}

/// The version in a kernel's `Linux version 6.6.164-4k (...)` banner, from a bare Image or an uncompressed boot.img.
pub fn linux_version(data: &[u8]) -> Option<String> {
    const MARK: &[u8] = b"Linux version ";
    data.windows(MARK.len()).enumerate().filter(|(_, w)| *w == MARK).find_map(|(i, _)| {
        let v: String =
            data[i + MARK.len()..].iter().take(20).map(|&b| b as char).take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        v.starts_with(|c: char| c.is_ascii_digit()).then_some(v)
    })
}

/// The newest KernelSU-Next + SUSFS zip in GitHub's release list built for this kernel version and `rom_name` commit.
/// The release notes name the commit as "`<rom_name>` @ `<sha>`". An asset without a published SHA-256 is not used.
pub fn pick_susfs_release(releases: &Value, version: &str, commit: &str, rom_name: &str) -> Result<RemoteFile, String> {
    let mark = format!("`{rom_name}` @ `");
    let ksun = format!("-{version}-KernelSU-Next_");
    releases
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| {
            let body = r["body"].as_str().unwrap_or_default();
            let built = body.split_once(&mark).and_then(|(_, rest)| rest.split('`').next()).unwrap_or_default();
            r["draft"] != true && built.len() >= 7 && (commit.starts_with(built) || built.starts_with(commit))
        })
        .flat_map(|r| r["assets"].as_array().into_iter().flatten())
        .find_map(|a| {
            let name = a["name"].as_str()?;
            // The name becomes a local path, so no separators.
            if !name.contains(&ksun) || !name.ends_with(".zip") || name.contains(['/', '\\']) {
                return None;
            }
            Some(RemoteFile {
                filename: name.to_string(),
                url: a["browser_download_url"].as_str()?.to_string(),
                sha256: a["digest"].as_str()?.strip_prefix("sha256:")?.to_string(),
                size: a["size"].as_u64()?,
            })
        })
        .ok_or_else(|| format!("No KernelSU-Next + SUSFS release for kernel {version} at commit {commit} yet."))
}

/// `dumpsys package <pkg>`: the integer `versionCode=NNN` (the first one). None when the package is not installed.
pub fn pkg_version_code(out: &str) -> Option<u64> {
    out.match_indices("versionCode=").find_map(|(i, _)| {
        let n: String = out[i + 12..].chars().take_while(char::is_ascii_digit).collect();
        n.parse().ok()
    })
}

/// Whether `ksud susfs support` / `ksud susfs version` say susfs is active in the running kernel. A version like
/// "2.4.0" or "v2.4.0" counts; a support line counts when it affirms support and does not deny it ("not"/"unsupported").
pub fn susfs_supported(support: &str, version: &str) -> bool {
    let s = support.trim().to_ascii_lowercase();
    let affirms = matches!(s.as_str(), "true" | "1" | "yes") || (s.contains("support") && !s.contains("not") && !s.contains("unsupport"));
    let v = version.trim().trim_start_matches('v');
    let versioned = v.split('.').count() >= 2 && v.starts_with(|c: char| c.is_ascii_digit());
    affirms || versioned
}

/// A `fastboot getvar <key>` line, e.g. "current-slot: b" -> "b". fastboot prints getvar to stderr.
pub fn fastboot_var(out: &str, key: &str) -> Option<String> {
    let needle = format!("{key}:");
    out.lines().find_map(|l| l.trim().strip_prefix(&needle).map(|v| v.trim().to_string())).filter(|v| !v.is_empty())
}

/// Number of module directories in `ls -1 /data/adb/modules` (blank lines and lost+found skipped). Paired with the
/// count of module mounts to spot "modules installed but nothing mounted" — the sign of a KSU manager older than the kernel.
pub fn module_dirs(ls: &str) -> usize {
    ls.lines().map(str::trim).filter(|l| !l.is_empty() && *l != "lost+found").count()
}

/// One `.env` line: KEY=value, optional quotes, `#` comments. Was `/^\s*([A-Z0-9_]+)\s*=\s*(.*?)\s*$/i`.
pub fn env_line(line: &str) -> Option<(String, String)> {
    if line.trim().starts_with('#') {
        return None;
    }
    let (k, v) = line.split_once('=')?;
    let k = k.trim();
    if k.is_empty() || !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    let v = v.trim();
    let unq = b"\"'".iter().find_map(|&q| {
        let b = v.as_bytes();
        (b.len() >= 2 && b[0] == q && b[b.len() - 1] == q).then(|| &v[1..v.len() - 1])
    });
    Some((k.to_string(), unq.unwrap_or(v).to_string()))
}

/// Number of devices in `adb devices` / `fastboot devices` output (lines of `serial<TAB or spaces>state`, header and blanks skipped).
pub fn device_count(out: &str) -> usize {
    out.lines()
        .filter(|l| !l.starts_with(char::is_whitespace))
        .filter(|l| {
            let mut t = l.split_whitespace();
            t.next().is_some() && t.next().is_some() && !l.starts_with("List of devices") && !l.starts_with('*')
        })
        .count()
}

/// Default device names for the OnePlus 13 (dodge). The bootloader reports the SoC board "sun", which other
/// SM8750 phones share, so "sun" is allowed in fastboot only.
pub const DODGE_ADB_DEVICES: &str = "dodge,OP5D55L1,OP5D0DL1";
pub const DODGE_FASTBOOT_PRODUCTS: &str = "dodge,OP5D55L1,OP5D0DL1,sun";

/// The adb and fastboot allow-lists for `device` from the configured strings. Empty lists, or lists still equal to
/// the dodge defaults while another codename is configured, follow `device` (fastboot also gets "sun" for dodge),
/// so changing only the codename works. Explicit custom lists are kept as they are.
pub fn device_lists(device: &str, aliases: &str, fastboot_products: &str) -> (Vec<String>, Vec<String>) {
    let dodge = device == "dodge";
    let mut adb = list(aliases);
    if adb.is_empty() || (!dodge && adb == list(DODGE_ADB_DEVICES)) {
        adb = vec![device.to_string()];
    }
    let mut fastboot = list(fastboot_products);
    if fastboot.is_empty() || (!dodge && fastboot == list(DODGE_FASTBOOT_PRODUCTS)) {
        fastboot = adb.clone();
        if dodge && !fastboot.iter().any(|p| p == "sun") {
            fastboot.push("sun".to_string());
        }
    }
    (adb, fastboot)
}

/// Whether `ro.product.device` (adb) or the bootloader's `product` (fastboot) is in the configured allow-list.
pub fn device_allowed(product: &str, fastboot: bool, adb_aliases: &[String], fastboot_products: &[String]) -> bool {
    let list = if fastboot { fastboot_products } else { adb_aliases };
    !product.is_empty() && list.iter().any(|p| p == product)
}

/// `fastboot getvar product` prints "product: sun" (to stderr) followed by "Finished. Total time: ...".
pub fn fastboot_product(out: &str) -> Option<String> {
    out.lines().find_map(|l| l.trim().strip_prefix("product:").map(|v| v.trim().to_string())).filter(|v| !v.is_empty())
}

/// The patched image KernelSU-Next wrote for this build: the newest `pattern` match from `stat -c '%Y %n'` lines whose
/// mtime is at or after `pushed_at` (device clock, seconds). Older leftovers from earlier builds are refused.
pub fn newest_patched(listing: &str, pushed_at: u64, pattern: &str) -> Result<String, String> {
    let mut all = 0;
    let mut best: Option<(u64, &str)> = None;
    for line in listing.lines() {
        let Some((mtime, path)) = line.trim().split_once(' ') else { continue };
        let (Ok(mtime), path) = (mtime.parse::<u64>(), path.trim()) else { continue };
        if path.is_empty() {
            continue;
        }
        all += 1;
        if mtime >= pushed_at && best.is_none_or(|(m, _)| mtime > m) {
            best = Some((mtime, path));
        }
    }
    match best {
        Some((_, path)) => Ok(path.to_string()),
        None if all == 0 => Err(format!("No {pattern} in /sdcard/Download.")),
        None => Err(format!(
            "Only {pattern} files older than this build's init_boot push were found ({all}). Patch the pushed init_boot again."
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATTERN: &str = "lineage-{version}-{date}-*-signed.zip";
    const DEVICE: &str = "dodge";
    const IMAGES: [&str; 3] = ["recovery.img", "init_boot.img", "build-manifest.xml"];

    fn image_list() -> Vec<String> {
        IMAGES.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn rom_names_cannot_leave_their_folder() {
        let any = "*{version}-{date}*";
        assert!(rom_version(PATTERN, "lineage-23.0-20261201-nightly-dodge-signed.zip", DEVICE).is_some());
        assert!(rom_version(any, "lineage-23.0-20261201-/../../x-signed.zip", DEVICE).is_none());
        assert!(rom_version(any, "lineage-23.0-20261201-..\\x-signed.zip", DEVICE).is_none());
    }

    #[test]
    fn rom_patterns_read_version_and_date() {
        assert_eq!(
            rom_version(PATTERN, "lineage-24.0-20261201-nightly-dodge-signed.zip", DEVICE),
            Some(("24.0".into(), "20261201".into()))
        );
        assert_eq!(
            rom_version("PixelOS_{device}-{version}-{date}-*.zip", "PixelOS_dodge-15-20250102-1234.zip", DEVICE),
            Some(("15".into(), "20250102".into()))
        );
        assert_eq!(
            rom_version("crDroidAndroid-{version}-{device}-{date}-v*.zip", "crDroidAndroid-15.0-dodge-20250102-v11.2.zip", DEVICE),
            Some(("15.0".into(), "20250102".into()))
        );
        assert_eq!(rom_version(PATTERN, "lineage-24.0-2026121-nightly-dodge-signed.zip", DEVICE), None);
        assert_eq!(rom_version(PATTERN, "PixelOS_dodge-15-20250102-1234.zip", DEVICE), None);
        assert_eq!(rom_version("lineage-*.zip", "lineage-24.0-20261201-x.zip", DEVICE), None);
        assert_eq!(rom_version("PixelOS_{device}-{version}-{date}-*.zip", "PixelOS_pixel-15-20250102-1234.zip", DEVICE), None);
        assert_eq!(rom_version(PATTERN, "lineage-24.0-20261201-nightly-dodge-signed", DEVICE), None);
    }

    #[test]
    fn build_date_must_be_eight_digits() {
        assert!(valid_build_date("20261105"));
        for bad in ["", "x", "2026110", "202611055", "2026-1105", "２０２６１１０５"] {
            assert!(!valid_build_date(bad), "{bad:?} should be rejected");
        }
    }

    #[test]
    fn already_installed_matches_the_script_test() {
        assert!(already_installed("23.0-20261105-NIGHTLY-dodge", "23.0", "20261105"));
        assert!(already_installed("lineage-23.0-20261105-NIGHTLY-dodge", "23.0", "20261105"));
        assert!(!already_installed("23.0-20261104-NIGHTLY-dodge", "23.0", "20261105"));
        assert!(!already_installed("22.2-20261105-NIGHTLY-dodge", "23.0", "20261105"));
        assert!(!already_installed("", "23.0", "20261105"));
        assert!(!already_installed("23.0-2026110-x", "23.0", "2026110"));
    }

    #[test]
    fn major_version_is_a_whole_token() {
        assert!(major_matches("23.0-20261105-NIGHTLY-dodge", "23.0"));
        assert!(major_matches("crDroidAndroid-15.0-20250102-dodge", "15.0"));
        assert!(major_matches("lineage-24.0-20261201-nightly-dodge", "24"));
        assert!(!major_matches("23.0-20261105-NIGHTLY-dodge", "24.0"));
        assert!(!major_matches("124.0-20261105-dodge", "24.0"));
        assert!(!major_matches("", "24.0"));
    }

    #[test]
    fn susfs_release_matches_version_and_commit() {
        let (version, commit) = kernel_release("6.6.164-4k-g2d6daf0b0524\r\n").unwrap();
        assert_eq!((version.as_str(), commit.as_str()), ("6.6.164", "2d6daf0b0524"));
        assert!(kernel_release("6.6.164-4k").is_none());
        assert_eq!(linux_version(b"Linux version %s\0Linux version 6.6.164-4k (x)").as_deref(), Some("6.6.164"));

        let asset = |name: &str| serde_json::json!({ "name": name, "browser_download_url": "u", "digest": "sha256:ab", "size": 1 });
        let releases = serde_json::json!([
            { "body": "`LineageOS` @ `0123456789`", "assets": [asset("AK3-6.6.164-KernelSU-Next_3-SUSFS.zip")] },
            { "body": "- `LineageOS` @ `2d6daf0b0`", "assets": [asset("AK3-6.6.164-BakaSU_1-SUSFS.zip"), asset("AK3-6.6.164-KernelSU-Next_2-SUSFS.zip")] },
        ]);
        assert_eq!(
            pick_susfs_release(&releases, &version, &commit, "LineageOS").unwrap().filename,
            "AK3-6.6.164-KernelSU-Next_2-SUSFS.zip"
        );
        assert!(pick_susfs_release(&releases, "6.6.144", &commit, "LineageOS").is_err());
        assert!(pick_susfs_release(&releases, &version, "fffffffffff", "LineageOS").is_err());
        assert!(pick_susfs_release(&releases, &version, &commit, "PixelOS").is_err());
    }

    #[test]
    fn adb() {
        assert_eq!(adb_state("List of devices attached\r\nabc123\tdevice\r\n\r\n").as_deref(), Some("device"));
        assert_eq!(adb_state("List of devices attached\nabc\tsideload\n").as_deref(), Some("sideload"));
        assert_eq!(adb_state("List of devices attached\n\n"), None);
        assert!(is_fastboot("abc123\t fastboot\n"));
        assert!(!is_fastboot("< waiting for any device >\n"));
        assert_eq!(adb_version("Android Debug Bridge version 1.0.41\nVersion 36.0.0-13206524\nInstalled as x").as_deref(), Some("Version 36.0.0-13206524"));
        assert_eq!(adb_version("nothing"), None);
    }

    #[test]
    fn command_line() {
        assert_eq!(split_line(r#"adb push "C:\a b\x.img" /sdcard"#), ["adb", "push", r"C:\a b\x.img", "/sdcard"]);
        assert_eq!(split_line(r#"  fastboot  getvar "unterminated  "#), ["fastboot", "getvar", "unterminated"]);
        assert_eq!(split_line(""), Vec::<String>::new());
    }

    #[test]
    fn custom_commands() {
        let check = |line: &str| {
            let parts = split_line(line);
            check_custom(&parts[0], &parts[1..])
        };
        for line in [
            "adb devices -l", "adb reboot", "adb reboot recovery", "adb shell getprop ro.product.device", "adb shell uname -r",
            "adb push x.img /sdcard/Download/", "adb pull /sdcard/Download/x.img", "adb install -r m.apk", "adb sideload rom.zip",
            "fastboot getvar current-slot", "fastboot reboot bootloader",
        ] {
            assert_eq!(check(line), Ok(false), "{line}");
        }
        assert_eq!(check("fastboot flash recovery r.img"), Ok(true));
        assert_eq!(check("fastboot flash init_boot i.img"), Ok(true));
        for line in [
            "fastboot flash userdata x.img", "fastboot flash metadata x.img", "fastboot flash super x.img", "fastboot flash cache x.img",
            "fastboot flash:raw userdata x.img", "fastboot --slot=all flash recovery r.img", "fastboot flash recovery -w",
            "fastboot flash recovery r.img -w", "fastboot -w", "fastboot --wipe", "fastboot erase userdata", "fastboot erase metadata",
            "fastboot format userdata", "fastboot format:ext4 metadata", "fastboot wipe-super s.img", "fastboot update x.zip",
            "fastboot flashall", "fastboot flashing lock", "fastboot flashing unlock", "fastboot oem lock",
            "fastboot delete-logical-partition system", "adb shell rm -rf /sdcard", "adb shell recovery --wipe_data",
            "adb shell getprop x;reboot", "adb shell getprop $(reboot)", "adb shell uname -r && reboot",
            "adb push x.img /dev/block/by-name/userdata", "adb push x.img /sdcard/../dev/block/x", "adb root", "adb -s abc reboot",
            "adb uninstall com.example",
        ] {
            assert!(check(line).is_err(), "{line} must be refused");
        }
    }

    #[test]
    fn sideload_output() {
        assert!(sideload_ok("serving: 'rom.zip'  (~99%)\r\nTotal xfer: 1.00x\n"));
        assert!(sideload_ok("serving: 'rom.zip'  (~47%)    adb: failed to read command: Success\n"));
        assert!(sideload_ok("serving: 'rom.zip'  (~46%)\rserving: 'rom.zip'  (~94%)\radb: failed to read command: No error"));
        assert!(!sideload_ok("serving: 'rom.zip'  (~12%)    adb: failed to read command: Success\n"));
        assert!(!sideload_ok("serving: 'rom.zip'  (~60%)    adb: failed to read command: Connection reset by peer\n"));
        assert!(!sideload_ok("adb: sideload connection failed: no devices/emulators found\n"));
        assert!(!sideload_ok(""));
    }

    #[test]
    fn releases() {
        let hash = "a".repeat(64);
        let f = |n: &str| serde_json::json!({ "filename": n, "url": format!("https://x/{n}"), "sha256": hash, "size": 1 });
        let build = |t: u64, d: &str| {
            let mut files = vec![f(&format!("lineage-24.0-{d}-nightly-dodge-signed.zip"))];
            files.extend(IMAGES.iter().map(|n| f(n)));
            serde_json::json!({ "datetime": t, "files": files })
        };
        let mut api = serde_json::json!([build(1, "20261110"), build(2, "20261117")]);
        assert!(pick_release(&api, "", PATTERN, DEVICE, &image_list()).unwrap().rom.filename.contains("20261117"));
        let old = pick_release(&api, "20261110", PATTERN, DEVICE, &image_list()).unwrap();
        assert!(old.rom.filename.contains("20261110"));
        assert_eq!(old.images.iter().map(|i| i.filename.as_str()).collect::<Vec<_>>(), IMAGES);
        assert!(pick_release(&api, "20260101", PATTERN, DEVICE, &image_list()).is_err());
        let dates: Vec<_> = list_builds(&api, PATTERN, DEVICE).into_iter().map(|b| b.0).collect();
        assert_eq!(dates, ["20261117", "20261110"]);
        // A configured image list needs only the files it names.
        let two: Vec<String> = list("recovery.img, init_boot.img");
        assert_eq!(pick_release(&api, "20261110", PATTERN, DEVICE, &two).unwrap().images.len(), 2);
        // Another ROM source's zip name and file list work with its own pattern.
        let pixel = serde_json::json!([{ "datetime": 3, "files": [
            f("PixelOS_dodge-15-20250102-1234.zip"), f("recovery.img"), f("init_boot.img"),
        ] }]);
        let pixel_pattern = "PixelOS_{device}-{version}-{date}-*.zip";
        assert!(pick_release(&pixel, "", pixel_pattern, DEVICE, &two).is_ok());
        assert!(pick_release(&pixel, "20250102", pixel_pattern, "pixel", &two).is_err());
        assert!(pick_release(&pixel, "", PATTERN, DEVICE, &two).is_err());
        // Image names become local paths, so folder separators are refused.
        let evil = list("recovery.img,../evil.img");
        assert!(pick_release(&api, "20261110", PATTERN, DEVICE, &evil).unwrap_err().contains("plain"));
        api[1]["files"][2]["sha256"] = "".into(); // init_boot.img without a hash: refuse rather than skip the check
        assert!(pick_release(&api, "", PATTERN, DEVICE, &image_list()).unwrap_err().contains("init_boot.img"));
    }

    #[test]
    fn misc() {
        assert_eq!(vermagic(b"xx\0vermagic=6.6.89-android15-8 SMP\0more").as_deref(), Some("vermagic=6.6.89-android15-8 SMP"));
        assert_eq!(vermagic(b"none"), None);
        assert_eq!(env_line(r#"DODGE_DATA_ROOT = "X:\Dodge" "#), Some(("DODGE_DATA_ROOT".into(), r"X:\Dodge".into())));
        assert_eq!(env_line("# DODGE_PLATFORM_TOOLS="), None);
        assert_eq!(env_line("bad key=1"), None);
        assert_eq!(kmi_version("android15-6.6"), "6.6");
        assert_eq!(kmi_version("6.6"), "6.6");
        assert!(safe_glob("kernelsu_next_patched_*.img"));
        assert!(!safe_glob("../x*.img") && !safe_glob("x;reboot") && !safe_glob(""));
    }

    #[test]
    fn device_allow_lists() {
        let adb = list("dodge, OP5D55L1,OP5D0DL1");
        let fastboot = list("dodge, OP5D55L1,OP5D0DL1,sun");
        assert_eq!(adb, ["dodge", "OP5D55L1", "OP5D0DL1"]);
        assert!(device_allowed("OP5D55L1", false, &adb, &fastboot) && device_allowed("sun", true, &adb, &fastboot));
        assert!(!device_allowed("sun", false, &adb, &fastboot) && !device_allowed("pixel", true, &adb, &fastboot));
        assert!(!device_allowed("", false, &adb, &fastboot));
        let pixel = list("pixel");
        let board = list("pixel,board");
        assert!(device_allowed("pixel", false, &pixel, &board) && device_allowed("board", true, &pixel, &board));
        assert!(!device_allowed("board", false, &pixel, &board));
    }

    #[test]
    fn device_lists_follow_the_codename() {
        let dodge = (list(DODGE_ADB_DEVICES), list(DODGE_FASTBOOT_PRODUCTS));
        assert_eq!(device_lists("dodge", DODGE_ADB_DEVICES, DODGE_FASTBOOT_PRODUCTS), dodge);
        assert_eq!(device_lists("dodge", "", ""), (list("dodge"), list("dodge,sun")));
        assert_eq!(device_lists("pixel", DODGE_ADB_DEVICES, DODGE_FASTBOOT_PRODUCTS), (list("pixel"), list("pixel")));
        assert_eq!(device_lists("pixel", "pixel,G9XYZ", "pixel,board"), (list("pixel,G9XYZ"), list("pixel,board")));
        assert_eq!(device_lists("pixel", "pixel,G9XYZ", ""), (list("pixel,G9XYZ"), list("pixel,G9XYZ")));
        assert_eq!(device_lists("pixel", "pixel,G9XYZ", DODGE_FASTBOOT_PRODUCTS), (list("pixel,G9XYZ"), list("pixel,G9XYZ")));
    }

    #[test]
    fn guards() {
        assert_eq!(device_count("List of devices attached\nabc\tdevice\ndef\toffline\n\n"), 2);
        assert_eq!(device_count("List of devices attached\n\n"), 0);
        assert_eq!(device_count("* daemon started successfully\nList of devices attached\nabc\tdevice\n"), 1);
        assert_eq!(device_count("abc123\tfastboot\n"), 1);
        assert_eq!(fastboot_product("product: dodge\nFinished. Total time: 0.001s\n").as_deref(), Some("dodge"));
        assert_eq!(fastboot_product("product: \nFinished.\n"), None);
        assert_eq!(fastboot_product("< waiting for any device >"), None);
    }

    #[test]
    fn susfs_markers() {
        assert!(has_susfs(b"\0\0Linux version 6.6.144-4k\0susfs_init\0"));
        assert!(!has_susfs(b"Linux version 6.6.144-4k-g01ee97578159\0"));
        assert_eq!(pkg_version_code("    versionCode=33766 minSdk=34\n    versionName=v3.4.2"), Some(33766));
        assert_eq!(pkg_version_code("Unable to find package"), None);
        // supported: a version, or an affirming support line; not a denial
        assert!(susfs_supported("", "2.4.0") && susfs_supported("", "v2.4.0"));
        assert!(susfs_supported("true", "") && susfs_supported("SUSFS is supported", ""));
        assert!(!susfs_supported("not supported", "") && !susfs_supported("unsupported", "") && !susfs_supported("", ""));
        assert_eq!(fastboot_var("current-slot: b\nFinished. Total time: 0.00s", "current-slot").as_deref(), Some("b"));
        assert_eq!(fastboot_var("(bootloader) slot-count: 2\n", "current-slot"), None);
        assert_eq!(module_dirs("tricky_store\nzygisk_vector\n\nlost+found\n"), 2);
        assert_eq!(module_dirs(""), 0);
    }

    #[test]
    fn patched_image() {
        let pat = "kernelsu_next_patched_*.img";
        let l = "100 /sdcard/Download/kernelsu_next_patched_a.img\n250 /sdcard/Download/kernelsu_next_patched_b.img\n";
        assert_eq!(newest_patched(l, 200, pat).as_deref(), Ok("/sdcard/Download/kernelsu_next_patched_b.img"));
        assert_eq!(newest_patched(l, 250, pat).as_deref(), Ok("/sdcard/Download/kernelsu_next_patched_b.img"));
        assert!(newest_patched(l, 251, pat).unwrap_err().contains("older"));
        assert!(newest_patched("", 0, "patched_*.img").unwrap_err().starts_with("No patched_"));
        assert!(newest_patched("stat: no such file\n", 0, pat).is_err());
        assert_eq!(newest_patched("300 /sdcard/Download/a b.img\n", 1, pat).as_deref(), Ok("/sdcard/Download/a b.img"));
    }

    #[test]
    fn ksud_comes_out_of_the_manager_apk() {
        assert_eq!(apk_path("package:/data/app/a/b/base.apk\n").as_deref(), Some("/data/app/a/b/base.apk"));
        assert_eq!(apk_path("package:\n"), None);
        assert_eq!(apk_path("Error: package not found\n"), None);
        let names: Vec<String> = ["lib/arm64-v8a/libksud.so", "lib/arm64-v8a/libmagiskboot.so", "classes.dex"].map(String::from).to_vec();
        assert_eq!(ksud_entry(&names, "arm64-v8a").as_deref(), Some("lib/arm64-v8a/libksud.so"));
        assert_eq!(ksud_entry(&names, "x86_64").as_deref(), Some("lib/arm64-v8a/libksud.so"));
        assert_eq!(ksud_entry(&["classes.dex".to_string()], "arm64-v8a"), None);
        assert_eq!(patched_name("kernelsu_next_patched_*.img", "20261208"), "kernelsu_next_patched_20261208.img");
        assert_eq!(patched_name("fixed.img", "20261208"), "fixed.img");
        assert!(safe_token("android15-6.6") && safe_token("com.rifsxd.ksunext") && safe_token("arm64-v8a"));
        assert!(!safe_token("") && !safe_token("a b") && !safe_token("a;b"));
    }
}
