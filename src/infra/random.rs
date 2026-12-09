//! Random text from the operating system.

use std::io::Read;

/// `bytes` random bytes from `/dev/urandom`, as lowercase hex. An error when the system has no
/// entropy to give: a caller that makes an identifier others must not guess does not fall back
/// on the clock.
pub fn hex(bytes: usize) -> Result<String, String> {
    let mut buf = vec![0u8; bytes];
    // Read by the byte count: `/dev/urandom` has no end, so reading it whole never returns.
    std::fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut buf))
        .map_err(|e| format!("cannot read /dev/urandom: {e}"))?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    #[test]
    fn hex_is_twice_as_long_as_the_bytes_asked_for_and_differs_between_calls() {
        let a = super::hex(8).unwrap();
        let b = super::hex(8).unwrap();
        assert_eq!(a.len(), 16);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }
}
