//! Time-based one-time passwords (RFC 6238: HMAC-SHA1, 30 s, 6 digits).

use data_encoding::BASE32_NOPAD;
use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;

pub(crate) const SECRET_LEN: usize = 20;
const STEP_SECS: i64 = 30;
/// Steps of clock drift tolerated either way.
const DRIFT: i64 = 1;

pub(crate) fn step_at(unix_secs: i64) -> i64 {
    unix_secs.div_euclid(STEP_SECS)
}

pub(crate) fn code(secret: &[u8], step: i64) -> u32 {
    let mut mac =
        <Hmac<Sha1> as KeyInit>::new_from_slice(secret).unwrap_or_else(|_| unreachable!());
    mac.update(&step.to_be_bytes());
    let digest = mac.finalize().into_bytes();
    let offset = (digest[digest.len() - 1] & 0x0f) as usize;
    let binary = u32::from_be_bytes([
        digest[offset] & 0x7f,
        digest[offset + 1],
        digest[offset + 2],
        digest[offset + 3],
    ]);
    binary % 1_000_000
}

/// The step `presented` matches near `now_step`, if any, skipping steps at
/// or before `last_used` so a code can't be replayed.
pub(crate) fn verify(
    secret: &[u8],
    presented: &str,
    now_step: i64,
    last_used: Option<i64>,
) -> Option<i64> {
    let presented: u32 = presented
        .trim()
        .parse()
        .ok()
        .filter(|_| presented.trim().len() == 6)?;
    (now_step - DRIFT..=now_step + DRIFT)
        .filter(|step| last_used.is_none_or(|last| *step > last))
        .find(|step| code(secret, *step) == presented)
}

pub(crate) fn encode_secret(secret: &[u8]) -> String {
    BASE32_NOPAD.encode(secret)
}

pub(crate) fn otpauth_uri(secret: &[u8], issuer: &str, account: &str) -> String {
    format!(
        "otpauth://totp/{}:{}?secret={}&issuer={}&algorithm=SHA1&digits=6&period=30",
        percent_encode(issuer),
        percent_encode(account),
        encode_secret(secret),
        percent_encode(issuer),
    )
}

fn percent_encode(value: &str) -> String {
    value
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 6238 appendix B, SHA-1 secret "12345678901234567890".
    #[test]
    fn matches_rfc_vectors() {
        let secret = b"12345678901234567890";
        assert_eq!(code(secret, step_at(59)), 287_082);
        assert_eq!(code(secret, step_at(1_111_111_109)), 81_804);
        assert_eq!(code(secret, step_at(2_000_000_000)), 279_037);
    }

    #[test]
    fn tolerates_drift_and_refuses_replay() {
        let secret = b"12345678901234567890";
        let now = step_at(1_111_111_109);
        let previous = format!("{:06}", code(secret, now - 1));
        assert_eq!(verify(secret, &previous, now, None), Some(now - 1));
        assert_eq!(verify(secret, &previous, now, Some(now - 1)), None);
        assert_eq!(
            verify(secret, &format!("{:06}", code(secret, now - 2)), now, None),
            None
        );
        assert_eq!(verify(secret, "12345", now, None), None);
    }

    #[test]
    fn uri_escapes_labels() {
        let uri = otpauth_uri(b"12345678901234567890", "My Club", "ana@example.com");
        assert!(uri.starts_with(
            "otpauth://totp/My%20Club:ana%40example.com?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&"
        ));
    }
}
