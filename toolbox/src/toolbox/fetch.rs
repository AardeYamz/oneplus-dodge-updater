//! Everything that reads or writes bytes off the network and the disk: verified downloads, file hashes, and unzipping.
use crate::hash;
use crate::parse::RemoteFile;
use crate::toolbox::Toolbox;
use crate::util::{err, file_name, R};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{BufWriter, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// Hash and progress read size. Big enough that a multi-GB image is a few thousand reads, not millions.
const HASH_BUF: usize = 1 << 20;
const COPY_BUF: usize = 1 << 16;

/// Bytes free on the volume that holds `path`, or `None` when there is no way to ask. `path` must exist.
/// The app runs on Windows and std has no free-space call, so this calls the one Win32 function it needs instead of
/// adding a crate.
#[cfg(windows)]
pub fn free_space(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(dir: *const u16, free: *mut u64, total: *mut u64, total_free: *mut u64) -> i32;
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut free = 0u64;
    // SAFETY: `wide` ends in NUL and the out-pointers are valid for the call.
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(free)
}

#[cfg(not(windows))]
pub fn free_space(_path: &Path) -> Option<u64> {
    None // Windows-only app: the Linux CI build cannot ask, so the check is skipped there.
}

impl Toolbox {
    /// Make `out` match the published SHA-256: keep it if it does, otherwise remove it and download it again.
    pub(crate) fn download(&self, f: &RemoteFile, out: &Path) -> R<()> {
        if out.exists() {
            self.log(&format!("Checking {}...", f.filename), "info");
            if self.sha256(out)? == f.sha256 {
                self.log(&format!("Already have {} (SHA-256 OK)", f.filename), "ok");
                return Ok(());
            }
            self.log(&format!("{} does not match the published SHA-256. Removing it.", f.filename), "err");
            fs::remove_file(out).map_err(err)?;
        }
        self.log(&format!("Downloading {}", f.url), "info");
        let res = self.http.get(&f.url).call().map_err(|e| match e {
            ureq::Error::StatusCode(code) => format!("Download failed ({code}): {}", f.url),
            e => e.to_string(),
        })?;
        let mut last = Instant::now() - Duration::from_secs(1);
        save_verified(res.into_body().into_reader(), out, &f.sha256, |done| {
            self.check_cancel()?;
            if last.elapsed() >= Duration::from_millis(250) {
                // keep IPC traffic down on multi-GB files
                last = Instant::now();
                self.progress(json!({ "label": f.filename, "done": done, "total": f.size }));
            }
            Ok(())
        })?;
        self.progress(serde_json::Value::Null);
        self.log(&format!("{} SHA-256 OK", f.filename), "ok");
        Ok(())
    }

    pub(crate) fn sha256(&self, file: &Path) -> R<String> {
        let mut f = fs::File::open(file).map_err(err)?;
        let mut h = Sha256::new();
        let mut buf = vec![0u8; HASH_BUF];
        loop {
            self.check_cancel()?;
            match f.read(&mut buf).map_err(err)? {
                0 => break,
                n => h.update(&buf[..n]),
            }
        }
        Ok(hash::hex(h.finalize()))
    }

    /// Path of a downloaded build image, re-checked against its published SHA-256 right before it is used.
    pub(crate) fn verified_image(&self, name: &str) -> R<PathBuf> {
        let (path, want) = self.need_target(|t| {
            let want = t.release.images.iter().find(|i| i.filename == name).map(|i| i.sha256.clone());
            (t.dir.join(name), want)
        })?;
        if !path.is_file() {
            return Err(format!("Missing {}. Run \"Download and verify\" first.", path.display()));
        }
        if Some(self.sha256(&path)?) != want {
            return Err(format!("{name} does not match the published SHA-256. Run \"Download and verify\" again."));
        }
        Ok(path)
    }
}

/// Stream `body` into `<out>.part` and rename it to `out` only if its SHA-256 is `sha256`. A short, wrong or
/// interrupted download leaves nothing behind. `on_chunk` gets the byte count so far and can stop the download.
pub fn save_verified(mut body: impl Read, out: &Path, sha256: &str, mut on_chunk: impl FnMut(u64) -> R<()>) -> R<()> {
    let tmp = PathBuf::from(format!("{}.part", out.display()));
    let mut write = || -> R<()> {
        let mut file = BufWriter::with_capacity(HASH_BUF, fs::File::create(&tmp).map_err(err)?);
        let mut h = Sha256::new();
        let mut buf = vec![0u8; COPY_BUF];
        let mut done = 0u64;
        loop {
            on_chunk(done)?;
            let n = body.read(&mut buf).map_err(err)?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(err)?;
            h.update(&buf[..n]);
            done += n as u64;
        }
        file.flush().map_err(err)?;
        drop(file);
        if hash::hex(h.finalize()) != sha256 {
            return Err(format!("SHA-256 mismatch after {done} bytes of {}. The download was removed; retry.", file_name(out)));
        }
        fs::rename(&tmp, out).map_err(err)
    };
    let r = write();
    if r.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    r
}

/// Extract `zip` into `dest`, skipping entries whose names would land outside it (`../x`, absolute paths).
pub fn unzip(zip: &Path, dest: &Path, cancelled: impl Fn() -> R<()>) -> R<()> {
    let mut a = zip::ZipArchive::new(fs::File::open(zip).map_err(err)?).map_err(err)?;
    for i in 0..a.len() {
        cancelled()?;
        let mut e = a.by_index(i).map_err(err)?;
        let Some(rel) = e.enclosed_name() else { continue };
        let p = dest.join(rel);
        if e.is_dir() {
            fs::create_dir_all(&p).map_err(err)?;
            continue;
        }
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).map_err(err)?;
        }
        let mut o = BufWriter::new(fs::File::create(&p).map_err(err)?);
        std::io::copy(&mut e, &mut o).map_err(err)?;
        o.flush().map_err(err)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn free_space_reads_an_existing_folder() {
        assert!(free_space(Path::new(".")).is_some_and(|n| n > 0));
        assert_eq!(free_space(Path::new("no-such-folder-here")), None);
    }

    #[cfg(not(windows))]
    #[test]
    fn free_space_is_unknown_off_windows() {
        assert_eq!(free_space(Path::new(".")), None);
    }

    #[test]
    fn unzip_skips_entries_outside_the_destination() {
        let base = std::env::temp_dir().join(format!("dodge-unzip-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let dest = base.join("dest");
        fs::create_dir_all(&dest).unwrap();
        let zip_path = base.join("crafted.zip");
        {
            let mut w = zip::ZipWriter::new(fs::File::create(&zip_path).unwrap());
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            for name in ["recovery.img", "../escaped.txt", "sub/../../escaped2.txt"] {
                w.start_file(name, opts).unwrap();
                w.write_all(b"x").unwrap();
            }
            w.finish().unwrap();
        }
        unzip(&zip_path, &dest, || Ok(())).unwrap();
        assert!(dest.join("recovery.img").exists());
        assert!(!base.join("escaped.txt").exists() && !base.join("escaped2.txt").exists());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn a_body_that_stops_sending_fails_the_read() {
        use std::io::Write;
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf);
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\npartial").unwrap();
            std::thread::sleep(Duration::from_secs(5)); // then nothing
        });
        let config = ureq::Agent::config_builder().timeout_per_read(Some(Duration::from_secs(1))).build();
        let agent: ureq::Agent = config.into();
        let res = agent.get(&format!("http://{addr}/x")).call().unwrap();
        let mut body = res.into_body().into_reader();
        let mut out = Vec::new();
        assert!(body.read_to_end(&mut out).is_err(), "a stalled body must not read as success");
        server.join().unwrap();
    }

    #[test]
    fn downloads_are_kept_only_when_the_hash_matches() {
        let base = std::env::temp_dir().join(format!("dodge-download-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let out = base.join("init_boot.img");
        let part = base.join("init_boot.img.part");
        // SHA-256 of "abc"
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(save_verified(&b"ab"[..], &out, abc, |_| Ok(())).unwrap_err().contains("mismatch")); // cut short
        assert!(!out.exists() && !part.exists());
        assert!(save_verified(&b"abc"[..], &out, abc, |_| Err("Cancelled.".into())).is_err());
        assert!(!out.exists() && !part.exists());
        save_verified(&b"abc"[..], &out, abc, |_| Ok(())).unwrap();
        assert_eq!(fs::read(&out).unwrap(), b"abc");
        assert!(!part.exists());
        let _ = fs::remove_dir_all(&base);
    }
}
