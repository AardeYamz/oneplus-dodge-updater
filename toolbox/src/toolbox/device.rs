//! Device state, the "is this really a dodge, and only one of them" guard, and the waits that every flash path needs.
use crate::parse;
use crate::toolbox::proc::must;
use crate::toolbox::Toolbox;
use crate::util::R;
use std::time::{Duration, Instant};

const BOOT_TIMEOUT: Duration = Duration::from_secs(20 * 60);

/// Asks `booted` until it says yes or `timeout` has passed, calling `pause` between tries.
fn poll_boot(timeout: Duration, mut booted: impl FnMut() -> R<bool>, mut pause: impl FnMut()) -> R<()> {
    let started = Instant::now();
    while started.elapsed() < timeout {
        if booted()? {
            return Ok(());
        }
        pause();
    }
    Err("The phone did not finish booting within 20 minutes. Check its screen, then run this step again.".into())
}

impl Toolbox {
    // --- Device state ---
    pub(crate) fn device_state(&self) -> String {
        let a = self.adb(&["devices"], true);
        if a.code == Some(0) {
            if let Some(s) = parse::adb_state(&a.out) {
                return s; // device | sideload | recovery | unauthorized; fastboot cannot also have it
            }
        }
        // Only when adb has no device is fastboot worth a second process spawn (every wait loop polls this).
        let f = self.fastboot(&["devices"], true);
        if f.code == Some(0) && parse::is_fastboot(&f.out) {
            return "fastboot".into();
        }
        if a.code == Some(0) { "none".into() } else { "no adb".into() }
    }

    pub(crate) fn wait_for(&self, state: &str, timeout_sec: u64) -> R<()> {
        if self.dry_run() {
            return Ok(()); // nothing was started, so there is nothing to wait for
        }
        self.log(&format!("Waiting for the phone in '{state}' mode..."), "info");
        for _ in 0..timeout_sec / 3 {
            self.check_cancel()?;
            if self.device_state() == state {
                return Ok(());
            }
            self.sleep(3000);
        }
        self.check_cancel()?;
        Err(format!("Phone never reached '{state}' mode."))
    }

    pub(crate) fn wait_boot(&self) -> R<()> {
        if self.dry_run() {
            return Ok(()); // the boot is not really happening, so the loop would never end
        }
        self.wait_for("device", 900)?;
        self.log("Waiting for boot to complete...", "info");
        let booted = || self.check_cancel().map(|()| self.prop("sys.boot_completed") == "1");
        poll_boot(BOOT_TIMEOUT, booted, || self.sleep(5000))
    }

    pub(crate) fn prop(&self, name: &str) -> String {
        self.adb(&["shell", "getprop", name], true).out.trim().to_string()
    }

    /// Refuse to continue unless exactly one device is attached and it is a `dodge`. Every flash path goes through
    /// `to_bootloader`, which calls this before it reboots the phone and again once it is in fastboot.
    pub(crate) fn guard_device(&self) -> R<()> {
        if self.dry_run() {
            return Ok(()); // the guard is about the phone, and no command reaches it
        }
        let fastboot = self.device_state() == "fastboot";
        let list = if fastboot { self.fastboot(&["devices"], true) } else { self.adb(&["devices"], true) };
        let n = parse::device_count(&list.out);
        if n != 1 {
            return Err(format!("Expected exactly one attached device, found {n}. Unplug the others and retry."));
        }
        let product = if fastboot {
            parse::fastboot_product(&self.fastboot(&["getvar", "product"], true).out)
        } else {
            Some(self.prop("ro.product.device")).filter(|p| !p.is_empty())
        };
        match product {
            Some(p) if parse::is_dodge(&p, fastboot) => Ok(()),
            Some(p) => Err(format!("Attached device is '{p}', not dodge. Refusing to flash.")),
            None => Err("Could not read the device model. Refusing to flash (expected dodge).".into()),
        }
    }

    pub(crate) fn to_bootloader(&self) -> R<()> {
        self.guard_device()?;
        if self.device_state() != "fastboot" {
            must(self.adb(&["reboot", "bootloader"], false))?;
            self.wait_for("fastboot", 60)?;
            self.guard_device()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_boot_wait_ends_on_boot_timeout_or_error() {
        let mut tries = 0;
        let third_time = || {
            tries += 1;
            Ok(tries == 3)
        };
        assert!(poll_boot(BOOT_TIMEOUT, third_time, || {}).is_ok());
        assert!(poll_boot(Duration::ZERO, || Ok(true), || {}).unwrap_err().contains("did not finish booting"));
        assert_eq!(poll_boot(BOOT_TIMEOUT, || Err("Cancelled.".into()), || {}), Err("Cancelled.".into()));
    }
}
