//! Verification codes for signing in (RFC 6238), and reading a QR code out of
//! a picture.
//!
//! The setup key is kept as an ordinary secret field named `otp`, in the
//! form every authenticator uses: `otpauth://totp/Label?secret=BASE32&…`.
//! Nothing new goes on the wire. The interface is never sent the key, only
//! the code it gives at this moment.

use crate::Res;

/// The field of an item that holds the setup key.
pub(crate) const FIELD: &str = "otp";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Algorithm {
    Sha1,
    Sha256,
    Sha512,
}

impl Algorithm {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Algorithm::Sha1 => "sha1",
            Algorithm::Sha256 => "sha256",
            Algorithm::Sha512 => "sha512",
        }
    }

    pub(crate) fn named(name: &str) -> Option<Algorithm> {
        match name.to_ascii_lowercase().replace('-', "").as_str() {
            "sha1" => Some(Algorithm::Sha1),
            "sha256" => Some(Algorithm::Sha256),
            "sha512" => Some(Algorithm::Sha512),
            _ => None,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Otp {
    pub secret: Vec<u8>,
    pub digits: u32,
    pub period: u64,
    pub algorithm: Algorithm,
    pub issuer: Option<String>,
    pub account: Option<String>,
}

const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

fn base32_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut bits, mut have) = (0u32, 0u32);
    for c in text.chars().filter(|c| !c.is_whitespace() && *c != '-' && *c != '=') {
        let n = ALPHABET.iter().position(|a| *a as char == c.to_ascii_uppercase())? as u32;
        bits = (bits << 5) | n;
        have += 5;
        if have >= 8 {
            have -= 8;
            out.push((bits >> have) as u8);
            bits &= (1 << have) - 1;
        }
    }
    (!out.is_empty()).then_some(out)
}

pub(crate) fn base32_encode(bytes: &[u8]) -> String {
    let mut out = String::new();
    let (mut bits, mut have) = (0u32, 0u32);
    for b in bytes {
        bits = (bits << 8) | *b as u32;
        have += 8;
        while have >= 5 {
            have -= 5;
            out.push(ALPHABET[((bits >> have) & 31) as usize] as char);
        }
        bits &= (1 << have) - 1;
    }
    if have > 0 {
        out.push(ALPHABET[((bits << (5 - have)) & 31) as usize] as char);
    }
    out
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%').then(|| text.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        match hex {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn percent_encode(text: &str) -> String {
    text.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

impl Otp {
    /// From what was scanned or typed: an `otpauth://` address, or just the
    /// key in letters and digits.
    pub(crate) fn parse(raw: &str) -> Res<Otp> {
        const NOT_A_KEY: &str = "That is not a setup key for verification codes. It is usually letters and the digits 2 to 7.";
        let raw = raw.trim();
        let mut otp = Otp { secret: Vec::new(), digits: 6, period: 30, algorithm: Algorithm::Sha1, issuer: None, account: None };
        let Some(rest) = raw.strip_prefix("otpauth://") else {
            otp.secret = base32_decode(raw).filter(|s| s.len() >= 5).ok_or(NOT_A_KEY)?;
            return Ok(otp);
        };
        let rest = rest.strip_prefix("totp/").ok_or("Only codes that change with the time are supported, not counted ones.")?;
        let (label, query) = rest.split_once('?').ok_or(NOT_A_KEY)?;
        let label = percent_decode(label);
        match label.split_once(':') {
            Some((issuer, account)) => {
                otp.issuer = Some(issuer.trim().to_string()).filter(|s| !s.is_empty());
                otp.account = Some(account.trim().to_string()).filter(|s| !s.is_empty());
            }
            None => otp.account = Some(label.trim().to_string()).filter(|s| !s.is_empty()),
        }
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            let value = percent_decode(value);
            match key.to_ascii_lowercase().as_str() {
                "secret" => otp.secret = base32_decode(&value).ok_or(NOT_A_KEY)?,
                "digits" => otp.digits = value.parse().ok().filter(|d| (6..=8).contains(d)).ok_or(NOT_A_KEY)?,
                "period" => otp.period = value.parse().ok().filter(|p| (5..=300).contains(p)).ok_or(NOT_A_KEY)?,
                "algorithm" => otp.algorithm = Algorithm::named(&value).ok_or(NOT_A_KEY)?,
                "issuer" => otp.issuer = Some(value).filter(|s| !s.is_empty()),
                _ => {}
            }
        }
        if otp.secret.is_empty() {
            return Err(NOT_A_KEY.into());
        }
        Ok(otp)
    }

    /// The form it is kept in, and the one other apps take.
    pub(crate) fn address(&self) -> String {
        let label = match (&self.issuer, &self.account) {
            (Some(i), Some(a)) => format!("{}:{}", percent_encode(i), percent_encode(a)),
            (None, Some(a)) => percent_encode(a),
            (Some(i), None) => percent_encode(i),
            (None, None) => String::new(),
        };
        let mut out = format!("otpauth://totp/{label}?secret={}", base32_encode(&self.secret));
        if let Some(issuer) = &self.issuer {
            out.push_str(&format!("&issuer={}", percent_encode(issuer)));
        }
        if self.algorithm != Algorithm::Sha1 {
            out.push_str(&format!("&algorithm={}", self.algorithm.name().to_uppercase()));
        }
        if self.digits != 6 {
            out.push_str(&format!("&digits={}", self.digits));
        }
        if self.period != 30 {
            out.push_str(&format!("&period={}", self.period));
        }
        out
    }

    /// The code at this moment, and how many seconds it has left.
    pub(crate) fn code(&self, now_ms: u64) -> (String, u64) {
        use hmac::{Hmac, KeyInit, Mac};
        let seconds = now_ms / 1000;
        let counter = (seconds / self.period).to_be_bytes();
        let mac: Vec<u8> = match self.algorithm {
            Algorithm::Sha1 => {
                let mut m = Hmac::<sha1::Sha1>::new_from_slice(&self.secret).expect("any key length");
                m.update(&counter);
                m.finalize().into_bytes().to_vec()
            }
            Algorithm::Sha256 => {
                let mut m = Hmac::<sha2::Sha256>::new_from_slice(&self.secret).expect("any key length");
                m.update(&counter);
                m.finalize().into_bytes().to_vec()
            }
            Algorithm::Sha512 => {
                let mut m = Hmac::<sha2::Sha512>::new_from_slice(&self.secret).expect("any key length");
                m.update(&counter);
                m.finalize().into_bytes().to_vec()
            }
        };
        let at = (mac[mac.len() - 1] & 15) as usize;
        let number = u32::from_be_bytes([mac[at] & 0x7f, mac[at + 1], mac[at + 2], mac[at + 3]]);
        let code = format!("{:0width$}", number % 10u32.pow(self.digits), width = self.digits as usize);
        (code, self.period - seconds % self.period)
    }
}

/// The text of a QR code in a picture, given as one byte of brightness for
/// each dot, row by row. The picture is looked at and dropped.
pub(crate) fn read_qr(width: usize, height: usize, luma: &[u8]) -> Option<String> {
    if width == 0 || height == 0 || width > 4096 || height > 4096 || luma.len() != width * height {
        return None;
    }
    let mut image = rqrr::PreparedImage::prepare_from_greyscale(width, height, |x, y| luma[y * width + x]);
    image.detect_grids().into_iter().find_map(|grid| grid.decode().ok().map(|(_, text)| text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_standards_own_examples() {
        // RFC 6238 appendix B, shortened to six digits.
        let otp = Otp::parse("GEZD GNBV GY3T QOJQ gezdgnbvgy3tqojq").unwrap();
        assert_eq!(otp.secret, b"12345678901234567890");
        assert_eq!(otp.code(59_000), ("287082".to_string(), 1));
        assert_eq!(otp.code(1_111_111_109_000).0, "081804");
        let eight = Otp::parse("otpauth://totp/Example:alice%40example.com?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&digits=8&issuer=Example").unwrap();
        assert_eq!(eight.code(1_234_567_890_000).0, "89005924");
        assert_eq!((eight.issuer.as_deref(), eight.account.as_deref()), (Some("Example"), Some("alice@example.com")));
        // What is kept reads back the same.
        assert_eq!(Otp::parse(&eight.address()).unwrap(), eight);
        let sha256 = Otp::parse("otpauth://totp/x?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZA&algorithm=SHA256&digits=8").unwrap();
        assert_eq!(sha256.code(59_000).0, "46119246");
        assert!(Otp::parse("hello 1890").is_err());
        assert!(Otp::parse("otpauth://hotp/x?secret=GEZDGNBVGY3TQOJQ&counter=1").unwrap_err().contains("counted"));
    }

    #[test]
    fn a_code_is_read_from_a_picture() {
        use qrcode::{Color, QrCode};
        let text = "otpauth://totp/Example:alice?secret=GEZDGNBVGY3TQOJQ";
        let code = QrCode::new(text.as_bytes()).unwrap();
        let (n, scale, quiet) = (code.width(), 4, 16);
        let side = n * scale + 2 * quiet;
        let mut luma = vec![255u8; side * side];
        for (i, c) in code.to_colors().iter().enumerate() {
            if *c == Color::Dark {
                let (x, y) = (i % n, i / n);
                for dy in 0..scale {
                    for dx in 0..scale {
                        luma[(quiet + y * scale + dy) * side + quiet + x * scale + dx] = 0;
                    }
                }
            }
        }
        assert_eq!(read_qr(side, side, &luma).as_deref(), Some(text));
        assert_eq!(read_qr(side, side, &vec![255u8; side * side]), None);
        assert_eq!(read_qr(side, side + 1, &luma), None);
    }

    /// A joining code holds an ML-KEM key and is about 125 squares across.
    /// It has to be read from what a phone camera gives: here three dots
    /// of picture to each square, which is a code filling under half the
    /// width of an ordinary camera picture.
    #[test]
    fn a_joining_code_is_read_at_the_size_a_camera_gives() {
        use topdrawer_core::{Entropy, Invite, Joining};
        struct Rng(u64);
        impl Entropy for Rng {
            fn fill(&mut self, buf: &mut [u8]) {
                for b in buf {
                    self.0 ^= self.0 << 13;
                    self.0 ^= self.0 >> 7;
                    self.0 ^= self.0 << 17;
                    *b = (self.0 >> 24) as u8;
                }
            }
        }
        let joining = Joining::new("Bobbette", "Samsung Galaxy S24", &mut Rng(0x5eed_1234_5678_9abc));
        let text = joining.invite().to_text();
        let rows = crate::people::qr(&text);
        let rows: Vec<&str> = rows.as_array().unwrap().iter().map(|r| r.as_str().unwrap()).collect();
        let n = rows.len();
        assert!((117..=133).contains(&n), "{n} squares across");
        for scale in [3, 4] {
            let quiet = 4 * scale;
            let side = n * scale + 2 * quiet;
            let mut luma = vec![235u8; side * side];
            for (y, row) in rows.iter().enumerate() {
                for (x, c) in row.bytes().enumerate() {
                    if c == b'1' {
                        for dy in 0..scale {
                            for dx in 0..scale {
                                luma[(quiet + y * scale + dy) * side + quiet + x * scale + dx] = 30;
                            }
                        }
                    }
                }
            }
            let read = read_qr(side, side, &luma).unwrap_or_else(|| panic!("not read at {scale} to a square"));
            assert_eq!(Invite::from_text(&read).as_ref(), Some(joining.invite()));
        }
    }
}
