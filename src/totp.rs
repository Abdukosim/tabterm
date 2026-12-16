//! One-time codes (TOTP, RFC 6238) for servers and gateways that ask for a
//! second factor. The secret is the `TimeOtp-Secret-Base32` field of a KeePass
//! entry; it stays in memory and is wiped when dropped.

use std::time::{SystemTime, UNIX_EPOCH};

use hmac::{Hmac, KeyInit, Mac};
use zeroize::Zeroizing;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Algorithm {
    Sha1,
    Sha256,
    Sha512,
}

#[derive(Clone)]
pub struct Totp {
    secret: Zeroizing<Vec<u8>>,
    digits: u32,
    period: u64,
    algorithm: Algorithm,
}

/// Decodes RFC 4648 base32; spaces, dashes and padding are ignored.
fn base32(text: &str) -> Option<Zeroizing<Vec<u8>>> {
    let mut out = Zeroizing::new(Vec::new());
    let (mut buffer, mut bits) = (0u32, 0u32);
    for c in text.chars() {
        let value = match c.to_ascii_uppercase() {
            c @ 'A'..='Z' => c as u32 - 'A' as u32,
            c @ '2'..='7' => c as u32 - '2' as u32 + 26,
            ' ' | '-' | '=' => continue,
            _ => return None,
        };
        buffer = (buffer << 5) | value;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    (!out.is_empty()).then_some(out)
}

impl Totp {
    /// `secret` is base32. `digits` 6-8, `period` in seconds; `algorithm` is
    /// KeePass's word (`HMAC-SHA-1`, `HMAC-SHA-256`, `HMAC-SHA-512`).
    pub fn new(secret: &str, digits: &str, period: &str, algorithm: &str) -> Option<Self> {
        let digits = digits.trim().parse().ok().filter(|d| (6..=8).contains(d));
        let period = period.trim().parse().ok().filter(|p| (5..=300).contains(p));
        let algorithm = match algorithm.trim().to_ascii_uppercase().as_str() {
            "" | "HMAC-SHA-1" | "SHA1" => Algorithm::Sha1,
            "HMAC-SHA-256" | "SHA256" => Algorithm::Sha256,
            "HMAC-SHA-512" | "SHA512" => Algorithm::Sha512,
            _ => return None,
        };
        Some(Self {
            secret: base32(secret)?,
            digits: digits.unwrap_or(6),
            period: period.unwrap_or(30),
            algorithm,
        })
    }

    fn at(&self, seconds: u64) -> Zeroizing<String> {
        let counter = (seconds / self.period).to_be_bytes();
        fn mac<M: Mac + KeyInit>(key: &[u8], data: &[u8]) -> Vec<u8> {
            let mut m = <M as KeyInit>::new_from_slice(key).expect("HMAC takes any key length");
            m.update(data);
            m.finalize().into_bytes().to_vec()
        }
        let hash = match self.algorithm {
            Algorithm::Sha1 => mac::<Hmac<sha1::Sha1>>(&self.secret, &counter),
            Algorithm::Sha256 => mac::<Hmac<sha2::Sha256>>(&self.secret, &counter),
            Algorithm::Sha512 => mac::<Hmac<sha2::Sha512>>(&self.secret, &counter),
        };
        let offset = usize::from(hash[hash.len() - 1] & 0x0f);
        let number = u32::from_be_bytes([
            hash[offset] & 0x7f,
            hash[offset + 1],
            hash[offset + 2],
            hash[offset + 3],
        ]);
        let code = number % 10u32.pow(self.digits);
        Zeroizing::new(format!("{code:0width$}", width = self.digits as usize))
    }

    /// The code to type now. A code that would run out within three seconds
    /// waits for the next one, so that it is still valid when it arrives.
    pub fn now(&self) -> Zeroizing<String> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        if self.period - now % self.period <= 3 {
            std::thread::sleep(std::time::Duration::from_secs(
                self.period - now % self.period + 1,
            ));
            return self.at(now + self.period);
        }
        self.at(now)
    }
}

/// A key as the user pastes it: plain base32, or an `otpauth://totp/...` link
/// (the text under a QR code). Only time-based codes are supported.
pub struct Import {
    secret: Zeroizing<String>,
    digits: u32,
    period: u32,
    algorithm: &'static str,
}

impl Import {
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        let (mut secret, mut digits, mut period, mut algorithm) =
            (text.to_string(), 6, 30, "HMAC-SHA-1");
        if text.len() >= 10
            && text.is_char_boundary(10)
            && text[..10].eq_ignore_ascii_case("otpauth://")
        {
            let rest = &text[10..];
            let kind = rest.split('/').next().unwrap_or("");
            if !kind.eq_ignore_ascii_case("totp") {
                return Err(format!(
                    "Only time-based (TOTP) keys are supported, not \"{kind}\"."
                ));
            }
            let query = rest.split_once('?').map_or("", |(_, q)| q);
            secret.clear();
            for pair in query.split('&') {
                let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
                match name.to_ascii_lowercase().as_str() {
                    "secret" => secret = value.to_string(),
                    "digits" => {
                        digits = value
                            .parse()
                            .ok()
                            .filter(|d| (6..=8).contains(d))
                            .ok_or("The number of digits must be 6, 7 or 8.")?;
                    }
                    "period" => {
                        period = value
                            .parse()
                            .ok()
                            .filter(|p| (5..=300).contains(p))
                            .ok_or("The period must be 5-300 seconds.")?;
                    }
                    "algorithm" => {
                        algorithm = match value.to_ascii_uppercase().as_str() {
                            "SHA1" => "HMAC-SHA-1",
                            "SHA256" => "HMAC-SHA-256",
                            "SHA512" => "HMAC-SHA-512",
                            _ => return Err("The algorithm must be SHA1, SHA256 or SHA512.".into()),
                        };
                    }
                    _ => {}
                }
            }
        }
        let clean: String = secret
            .chars()
            .filter(|c| !matches!(c, ' ' | '-' | '='))
            .map(|c| c.to_ascii_uppercase())
            .collect();
        if base32(&clean).is_none() || clean.len() < 8 {
            return Err("This is not a valid key (base32 letters A-Z and digits 2-7).".into());
        }
        Ok(Self {
            secret: Zeroizing::new(clean),
            digits,
            period,
            algorithm,
        })
    }

    /// "TOTP, SHA-1, 6 digits, 30 s"
    pub fn describe(&self) -> String {
        format!(
            "TOTP, {}, {} digits, {} s",
            self.algorithm.trim_start_matches("HMAC-"),
            self.digits,
            self.period
        )
    }

    /// The fields of a KeePass entry: name and value.
    pub fn fields(&self) -> [(&'static str, String); 4] {
        [
            ("TimeOtp-Secret-Base32", self.secret.to_string()),
            ("TimeOtp-Length", self.digits.to_string()),
            ("TimeOtp-Period", self.period.to_string()),
            ("TimeOtp-Algorithm", self.algorithm.to_string()),
        ]
    }

    /// The code that this key gives now, to compare with the app.
    pub fn code_now(&self) -> Option<Zeroizing<String>> {
        let totp = Totp::new(
            &self.secret,
            &self.digits.to_string(),
            &self.period.to_string(),
            self.algorithm,
        )?;
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        Some(totp.at(seconds))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(secret: &[u8], digits: u32, algorithm: Algorithm) -> Totp {
        Totp {
            secret: Zeroizing::new(secret.to_vec()),
            digits,
            period: 30,
            algorithm,
        }
    }

    #[test]
    fn rfc_6238_vectors() {
        let s1 = b"12345678901234567890";
        let s256 = b"12345678901234567890123456789012";
        let s512 = b"1234567890123456789012345678901234567890123456789012345678901234";
        assert_eq!(&*raw(s1, 8, Algorithm::Sha1).at(59), "94287082");
        assert_eq!(&*raw(s256, 8, Algorithm::Sha256).at(59), "46119246");
        assert_eq!(&*raw(s512, 8, Algorithm::Sha512).at(59), "90693936");
        assert_eq!(&*raw(s1, 8, Algorithm::Sha1).at(1111111109), "07081804");
        assert_eq!(&*raw(s1, 6, Algorithm::Sha1).at(59), "287082");
    }

    #[test]
    fn base32_and_keepass_words() {
        // "12345678901234567890" in base32
        let t = Totp::new("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ", "6", "30", "HMAC-SHA-1").unwrap();
        assert_eq!(&*t.at(59), "287082");
        assert!(Totp::new("gezd gnbv-GY3TQOJQ", "", "", "").is_some());
        assert!(Totp::new("not base32!", "", "", "").is_none());
        assert!(Totp::new("GEZDGNBV", "", "", "MD5").is_none());
    }

    #[test]
    fn imports_a_plain_key_and_a_link() {
        let plain = Import::parse("gezd gnbv-gy3t qojq").unwrap();
        assert_eq!(plain.describe(), "TOTP, SHA-1, 6 digits, 30 s");
        let link = Import::parse(
            "otpauth://totp/a:b?secret=GEZDGNBVGY3TQOJQ&digits=8&period=60&algorithm=SHA256",
        )
        .unwrap();
        assert_eq!(link.describe(), "TOTP, SHA-256, 8 digits, 60 s");
        assert!(Import::parse("otpauth://hotp/x?secret=GEZDGNBVGY3TQOJQ").is_err());
        assert!(Import::parse("not a key!").is_err());
        assert!(link.code_now().is_some_and(|c| c.len() == 8));
    }
}
