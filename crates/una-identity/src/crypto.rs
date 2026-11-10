//! Tokens, password hashing, CSRF tokens and secret encryption.

use anyhow::{Context, anyhow};
use argon2::{Argon2, PasswordHasher, PasswordVerifier};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chacha20poly1305::aead::Aead;
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use hmac::{Hmac, Mac};
use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use una_core::Id;

/// Prefix of password hashes imported from UNA (`sha1(md5(password) . salt)`).
pub(crate) const LEGACY_PREFIX: &str = "una-legacy$";
const NONCE_LEN: usize = 24;

/// 256 random bits, base64url: a session, reset or verification token.
pub(crate) fn random_token() -> anyhow::Result<String> {
    Ok(URL_SAFE_NO_PAD.encode(random_bytes::<32>()?))
}

pub(crate) fn random_bytes<const N: usize>() -> anyhow::Result<[u8; N]> {
    let mut bytes = [0_u8; N];
    getrandom::fill(&mut bytes).map_err(|e| anyhow!("system RNG failed: {e}"))?;
    Ok(bytes)
}

/// Tokens are stored only as their SHA-256.
pub(crate) fn hash_token(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

pub async fn hash_password(password: String) -> anyhow::Result<String> {
    tokio::task::spawn_blocking(move || {
        Argon2::default()
            .hash_password(password.as_bytes())
            .map(|hash| hash.to_string())
            .map_err(|e| anyhow!("hashing a password failed: {e}"))
    })
    .await
    .context("password hashing task failed")?
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PasswordCheck {
    Invalid,
    Valid,
    /// Valid, and stored with a scheme that should be upgraded now.
    ValidNeedsRehash,
}

/// Checks `password` against a stored hash; with `None`, burns the same
/// time against a dummy hash so unknown emails can't be told apart.
pub(crate) async fn verify_password(
    password: String,
    stored: Option<String>,
    dummy: String,
) -> PasswordCheck {
    let result = tokio::task::spawn_blocking(move || match stored {
        Some(stored) if stored.starts_with(LEGACY_PREFIX) => {
            // UNA's hash is fast; the dummy keeps a wrong guess as slow as
            // any other, so timing doesn't tell imported accounts apart.
            if verify_legacy(&password, &stored) {
                PasswordCheck::ValidNeedsRehash
            } else {
                let _ = Argon2::default().verify_password(password.as_bytes(), dummy.as_str());
                PasswordCheck::Invalid
            }
        }
        Some(stored) => {
            match Argon2::default().verify_password(password.as_bytes(), stored.as_str()) {
                Ok(()) => PasswordCheck::Valid,
                Err(_) => PasswordCheck::Invalid,
            }
        }
        None => {
            let _ = Argon2::default().verify_password(password.as_bytes(), dummy.as_str());
            PasswordCheck::Invalid
        }
    })
    .await;
    result.unwrap_or(PasswordCheck::Invalid)
}

/// UNA stored `sha1(md5(password) . salt)` as hex: `una-legacy$<salt>$<sha1>`.
fn verify_legacy(password: &str, stored: &str) -> bool {
    let Some((salt, expected)) = stored[LEGACY_PREFIX.len()..].split_once('$') else {
        return false;
    };
    let md5 = hex(&Md5::digest(password.as_bytes()));
    let sha1 = hex(&Sha1::digest(format!("{md5}{salt}").as_bytes()));
    sha1.as_bytes()
        .ct_eq(expected.to_ascii_lowercase().as_bytes())
        .into()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Keys derived from the server secret, one per purpose.
pub(crate) struct Keys {
    csrf: [u8; 32],
    secrets: [u8; 32],
}

impl Keys {
    pub(crate) fn derive(secret: &str) -> Self {
        let derive = |label: &str| -> [u8; 32] {
            let mut hasher = Sha256::new();
            hasher.update(label.as_bytes());
            hasher.update([0]);
            hasher.update(secret.as_bytes());
            hasher.finalize().into()
        };
        Self {
            csrf: derive("una.csrf.v1"),
            secrets: derive("una.secrets.v1"),
        }
    }

    /// The CSRF token of a cookie session: unforgeable without the server
    /// secret, and stable for the session's lifetime.
    pub(crate) fn csrf_token(&self, session_id: Id) -> String {
        URL_SAFE_NO_PAD.encode(self.csrf_mac(session_id))
    }

    pub(crate) fn csrf_matches(&self, session_id: Id, presented: &str) -> bool {
        match URL_SAFE_NO_PAD.decode(presented) {
            Ok(bytes) => bytes.ct_eq(&self.csrf_mac(session_id)).into(),
            Err(_) => false,
        }
    }

    fn csrf_mac(&self, session_id: Id) -> Vec<u8> {
        let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(&self.csrf)
            .unwrap_or_else(|_| unreachable!());
        mac.update(&session_id.get().to_be_bytes());
        mac.finalize().into_bytes().to_vec()
    }

    /// Encrypts a secret for storage: `nonce || ciphertext`.
    pub(crate) fn seal(&self, plaintext: &[u8]) -> anyhow::Result<Vec<u8>> {
        let cipher =
            XChaCha20Poly1305::new_from_slice(&self.secrets).map_err(|e| anyhow!("{e}"))?;
        let nonce_bytes = random_bytes::<NONCE_LEN>()?;
        let nonce = XNonce::try_from(&nonce_bytes[..]).map_err(|_| anyhow!("bad nonce length"))?;
        let mut sealed = nonce_bytes.to_vec();
        sealed.extend(
            cipher
                .encrypt(&nonce, plaintext)
                .map_err(|_| anyhow!("encryption failed"))?,
        );
        Ok(sealed)
    }

    pub(crate) fn open(&self, sealed: &[u8]) -> anyhow::Result<Vec<u8>> {
        if sealed.len() < NONCE_LEN {
            anyhow::bail!("sealed secret is too short");
        }
        let cipher =
            XChaCha20Poly1305::new_from_slice(&self.secrets).map_err(|e| anyhow!("{e}"))?;
        let (nonce, ciphertext) = sealed.split_at(NONCE_LEN);
        let nonce = XNonce::try_from(nonce).map_err(|_| anyhow!("bad nonce length"))?;
        cipher
            .decrypt(&nonce, ciphertext)
            .map_err(|_| anyhow!("decryption failed; was secret_key changed?"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_una_hashes_verify() {
        // sha1(md5("secret") . "abc12345"), as UNA's encryptUserPwd computes it.
        let md5 = hex(&Md5::digest(b"secret"));
        let sha1 = hex(&Sha1::digest(format!("{md5}abc12345").as_bytes()));
        let stored = format!("{LEGACY_PREFIX}abc12345${sha1}");
        assert!(verify_legacy("secret", &stored));
        assert!(!verify_legacy("Secret", &stored));
        assert!(!verify_legacy("secret", "una-legacy$nosalt"));
    }

    #[tokio::test]
    async fn argon2_round_trip_and_dummy() {
        let hash = hash_password("correct horse".into()).await.unwrap();
        assert!(hash.starts_with("$argon2id$"));
        let dummy = hash.clone();
        assert_eq!(
            verify_password("correct horse".into(), Some(hash.clone()), dummy.clone()).await,
            PasswordCheck::Valid
        );
        assert_eq!(
            verify_password("wrong".into(), Some(hash), dummy.clone()).await,
            PasswordCheck::Invalid
        );
        assert_eq!(
            verify_password("correct horse".into(), None, dummy).await,
            PasswordCheck::Invalid
        );
    }

    #[test]
    fn csrf_tokens_bind_to_session_and_secret() {
        let keys = Keys::derive("a secret that is long enough for tests");
        let token = keys.csrf_token(Id::from_raw(42));
        assert!(keys.csrf_matches(Id::from_raw(42), &token));
        assert!(!keys.csrf_matches(Id::from_raw(43), &token));
        assert!(!Keys::derive("another secret").csrf_matches(Id::from_raw(42), &token));
        assert!(!keys.csrf_matches(Id::from_raw(42), "garbage!"));
    }

    #[test]
    fn sealed_secrets_round_trip_and_detect_tampering() {
        let keys = Keys::derive("a secret that is long enough for tests");
        let mut sealed = keys.seal(b"totp secret").unwrap();
        assert_eq!(keys.open(&sealed).unwrap(), b"totp secret");
        let last = sealed.len() - 1;
        sealed[last] ^= 1;
        assert!(keys.open(&sealed).is_err());
    }
}
