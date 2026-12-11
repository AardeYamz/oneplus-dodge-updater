//! Lowercase hex for SHA-256 digests. Shared by the app and by build.rs (included with `#[path]`), so both spell a
//! hash the same way and neither allocates a String per byte.
const HEX: [u8; 16] = *b"0123456789abcdef";

/// Lowercase hex of `bytes`. Same output as the `format!("{b:02x}")` loop it replaces, without one allocation per byte.
pub fn hex(bytes: impl AsRef<[u8]>) -> String {
    let bytes = bytes.as_ref();
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    #[test]
    fn matches_the_format_macro() {
        let digest = Sha256::digest(b"abc");
        let want = digest.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(hex(digest.as_slice()), want);
        assert_eq!(hex(digest.as_slice()), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(hex([]), "");
        assert_eq!(hex([0x00, 0x0f, 0xf0, 0xff]), "000ff0ff");
    }
}
