//! Small helpers shared by the modules: the error type, a panic-tolerant lock, path formatting and the streaming
//! UTF-8 decoder used for child output.
use std::{
    fs,
    path::Path,
    sync::{Mutex, MutexGuard},
};

pub type R<T> = Result<T, String>;

pub fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// Lock that survives a thread that panicked while holding it. With `panic = "abort"` in the release profile a plain
/// `unwrap()` on a poisoned lock would take the process down mid-update instead of failing one step.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn size_is(file: &Path, bytes: u64) -> bool {
    fs::metadata(file).is_ok_and(|m| m.len() == bytes)
}

pub fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

pub fn path_str(p: &Path) -> String {
    p.display().to_string()
}

/// Decode `chunk` as UTF-8, holding an unfinished character in `carry` until the next chunk and replacing bytes that
/// can never be valid. A 3-byte character split across two reads used to reach the log as two U+FFFDs.
pub fn decode(carry: &mut Vec<u8>, chunk: &[u8]) -> String {
    carry.extend_from_slice(chunk);
    let mut text = String::with_capacity(carry.len());
    let mut start = 0;
    while start < carry.len() {
        match std::str::from_utf8(&carry[start..]) {
            Ok(s) => {
                text.push_str(s);
                start = carry.len();
            }
            Err(e) => {
                let valid = start + e.valid_up_to();
                text.push_str(std::str::from_utf8(&carry[start..valid]).unwrap_or_default());
                start = valid;
                match e.error_len() {
                    Some(len) => {
                        text.push(char::REPLACEMENT_CHARACTER);
                        start += len;
                    }
                    None => break, // an unfinished character: keep it for the next chunk
                }
            }
        }
    }
    carry.drain(..start);
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_a_character_split_across_chunks() {
        let euro = "€".as_bytes(); // 3 bytes
        let mut carry = Vec::new();
        assert_eq!(decode(&mut carry, &euro[..2]), "");
        assert_eq!(carry.len(), 2);
        assert_eq!(decode(&mut carry, &euro[2..]), "€");
        assert!(carry.is_empty());
    }

    #[test]
    fn replaces_bytes_that_are_not_utf8() {
        let mut carry = Vec::new();
        assert_eq!(decode(&mut carry, b"ok\xff!"), "ok\u{fffd}!");
        assert!(carry.is_empty());
    }

    #[test]
    fn keeps_ascii_intact() {
        let mut carry = Vec::new();
        assert_eq!(decode(&mut carry, b"Total xfer: 1.00x\n"), "Total xfer: 1.00x\n");
    }
}
