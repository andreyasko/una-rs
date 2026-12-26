//! Unsubscribe tokens: which account an email went to and what kind of
//! email it was, signed with a key derived from the server secret, so a
//! link in an email works without signing in and can't be made for another
//! account. They don't expire; rotating `secret_key` voids them all.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use una_core::Id;

use crate::EmailClass;

/// Bytes of the MAC kept in a token: 128 bits.
const MAC_LEN: usize = 16;
/// The account id and the class.
const PAYLOAD_LEN: usize = 9;

pub(crate) struct UnsubscribeKey([u8; 32]);

impl UnsubscribeKey {
    pub(crate) fn derive(secret: &str) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(b"una.unsubscribe.v1");
        hasher.update([0]);
        hasher.update(secret.as_bytes());
        Self(hasher.finalize().into())
    }

    fn mac(&self, payload: &[u8]) -> Vec<u8> {
        let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(&self.0)
            .unwrap_or_else(|_| unreachable!());
        mac.update(payload);
        mac.finalize().into_bytes()[..MAC_LEN].to_vec()
    }

    /// The token for `account`'s emails of `class`, base64url.
    pub(crate) fn token(&self, account: Id, class: EmailClass) -> String {
        let mut bytes = Vec::with_capacity(PAYLOAD_LEN + MAC_LEN);
        bytes.extend(account.get().to_be_bytes());
        bytes.push(class.byte());
        let mac = self.mac(&bytes);
        bytes.extend(mac);
        URL_SAFE_NO_PAD.encode(bytes)
    }

    /// The account and class a token was made for, if this server made it.
    /// System emails have no token.
    pub(crate) fn check(&self, token: &str) -> Option<(Id, EmailClass)> {
        if token.len() > 64 {
            return None;
        }
        let bytes = URL_SAFE_NO_PAD.decode(token).ok()?;
        if bytes.len() != PAYLOAD_LEN + MAC_LEN {
            return None;
        }
        let (payload, mac) = bytes.split_at(PAYLOAD_LEN);
        if !bool::from(self.mac(payload).ct_eq(mac)) {
            return None;
        }
        let class = EmailClass::from_byte(payload[8]).filter(|c| *c != EmailClass::System)?;
        let mut id = [0_u8; 8];
        id.copy_from_slice(&payload[..8]);
        Some((Id::from_raw(i64::from_be_bytes(id)), class))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_round_trip_and_refuse_changes() {
        let key = UnsubscribeKey::derive("a server secret of some length");
        let token = key.token(Id::from_raw(42), EmailClass::Notification);
        assert_eq!(
            key.check(&token),
            Some((Id::from_raw(42), EmailClass::Notification))
        );
        // The web app tells a link cut short by this shape
        // (`web/src/blocks/form.tsx`, `mailed`).
        assert_eq!(token.len(), 34);
        assert!(
            token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        );
        let news = key.token(Id::from_raw(42), EmailClass::News);
        assert_ne!(news, token);
        assert_eq!(key.check(&news), Some((Id::from_raw(42), EmailClass::News)));
        // Another account's id with this MAC, another secret, garbage.
        let mut bytes = URL_SAFE_NO_PAD.decode(&token).unwrap();
        bytes[7] ^= 1;
        assert_eq!(key.check(&URL_SAFE_NO_PAD.encode(&bytes)), None);
        let other = UnsubscribeKey::derive("another secret");
        assert_eq!(other.check(&token), None);
        assert_eq!(key.check("not a token"), None);
        assert_eq!(key.check(""), None);
        // A system email can't be unsubscribed from, even with a valid MAC.
        let system = key.token(Id::from_raw(42), EmailClass::System);
        assert_eq!(key.check(&system), None);
    }
}
