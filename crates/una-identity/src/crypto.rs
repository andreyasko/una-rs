//! Tokens, password hashing, CSRF tokens and secret encryption.

use std::sync::LazyLock;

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
use tokio::sync::Semaphore;
use una_core::Id;
use una_kernel::digest::hex;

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

/// The characters of a mailed code: Crockford's base32, which leaves out
/// the letters read as digits (I, L, O) and U.
const CODE_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Eight characters of [`CODE_ALPHABET`] (40 random bits): a code mailed to
/// confirm a session, typed where a link can't be opened.
pub(crate) fn mail_code() -> anyhow::Result<String> {
    let bytes = random_bytes::<8>()?;
    Ok(bytes
        .iter()
        .map(|b| char::from(CODE_ALPHABET[usize::from(b & 31)]))
        .collect())
}

/// A typed code as [`mail_code`] made it: upper case, without spaces or
/// dashes, the letters people take for digits read as them. `None` when it
/// can't be one.
pub(crate) fn normalize_mail_code(typed: &str) -> Option<String> {
    let code: String = typed
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        })
        .collect();
    (code.len() == 8 && code.bytes().all(|b| CODE_ALPHABET.contains(&b))).then_some(code)
}

/// Tokens are stored only as their SHA-256.
pub(crate) fn hash_token(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// Turns at argon2 in this process: each hash holds 19 MiB and a core, so
/// a burst of sign-ins waits here instead of starting them all at once.
static HASHING: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(hashes_at_once()));

fn hashes_at_once() -> usize {
    std::thread::available_parallelism().map_or(2, |cores| cores.get().max(2))
}

/// Runs `work` on a blocking thread when it's its turn. A request that goes
/// away while it waits gives its place up.
async fn hashing<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> anyhow::Result<T> {
    let turn = HASHING.acquire().await?;
    tokio::task::spawn_blocking(move || {
        // Held until the hash ends, also when the request is gone.
        let _turn = turn;
        work()
    })
    .await
    .context("password hashing task failed")
}

pub async fn hash_password(password: String) -> anyhow::Result<String> {
    hashing(move || {
        Argon2::default()
            .hash_password(password.as_bytes())
            .map(|hash| hash.to_string())
            .map_err(|e| anyhow!("hashing a password failed: {e}"))
    })
    .await?
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PasswordCheck {
    Invalid,
    Valid,
    /// Valid, and stored with a scheme that should be upgraded now.
    ValidNeedsRehash,
}

/// Checks `password` against a stored hash; with `None`, burns the same
/// time against a dummy hash so unknown emails can't be told apart. An error
/// is a check that couldn't be made, never a wrong password.
pub(crate) async fn verify_password(
    password: String,
    stored: Option<String>,
    dummy: String,
) -> anyhow::Result<PasswordCheck> {
    hashing(move || match stored {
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
    .await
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

/// Keys derived from the server secret, one per purpose.
pub(crate) struct Keys {
    csrf: [u8; 32],
    secrets: [u8; 32],
    mail_codes: [u8; 32],
    sign_in_codes: [u8; 32],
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
            mail_codes: derive("una.mail-codes.v1"),
            sign_in_codes: derive("una.sign-in-codes.v1"),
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

    /// What is kept of a code mailed to confirm a session: a MAC of the
    /// code with the account and the session it is for, so the stored value
    /// is useless without the server secret, and a code works only where it
    /// was asked for.
    pub(crate) fn mail_code_mac(&self, account: Id, session: Id, code: &str) -> String {
        let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(&self.mail_codes)
            .unwrap_or_else(|_| unreachable!());
        mac.update(&account.get().to_be_bytes());
        mac.update(&session.get().to_be_bytes());
        mac.update(code.as_bytes());
        URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
    }

    /// Whether `code` is the one `stored` was made from, for `account` and
    /// `session`, compared in constant time.
    pub(crate) fn mail_code_matches(
        &self,
        account: Id,
        session: Id,
        code: &str,
        stored: &str,
    ) -> bool {
        self.mail_code_mac(account, session, code)
            .as_bytes()
            .ct_eq(stored.as_bytes())
            .into()
    }

    /// What is kept of a code mailed to sign in with: a MAC of it with the
    /// row it is for, as of a confirmation's.
    pub(crate) fn sign_in_code_mac(&self, row: Id, code: &str) -> String {
        let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(&self.sign_in_codes)
            .unwrap_or_else(|_| unreachable!());
        mac.update(&row.get().to_be_bytes());
        mac.update(code.as_bytes());
        URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
    }

    pub(crate) fn sign_in_code_matches(&self, row: Id, code: &str, stored: &str) -> bool {
        self.sign_in_code_mac(row, code)
            .as_bytes()
            .ct_eq(stored.as_bytes())
            .into()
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
    use std::time::Duration;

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
            verify_password("correct horse".into(), Some(hash.clone()), dummy.clone())
                .await
                .unwrap(),
            PasswordCheck::Valid
        );
        assert_eq!(
            verify_password("wrong".into(), Some(hash), dummy.clone())
                .await
                .unwrap(),
            PasswordCheck::Invalid
        );
        assert_eq!(
            verify_password("correct horse".into(), None, dummy)
                .await
                .unwrap(),
            PasswordCheck::Invalid
        );
    }

    /// Every turn at once, held by someone else.
    async fn all_turns() -> tokio::sync::SemaphorePermit<'static> {
        HASHING
            .acquire_many(u32::try_from(hashes_at_once()).unwrap())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn password_work_waits_for_its_turn() {
        let hash = hash_password("correct horse".into()).await.unwrap();
        let others = all_turns().await;
        let mut checking = std::pin::pin!(verify_password(
            "correct horse".into(),
            Some(hash.clone()),
            hash
        ));
        let mut hashing = std::pin::pin!(hash_password("another".into()));
        let moment = Duration::from_millis(300);
        let early = tokio::time::timeout(moment, &mut checking).await;
        assert!(early.is_err(), "every core is hashing: {early:?}");
        let early = tokio::time::timeout(moment, &mut hashing).await;
        assert!(early.is_err(), "every core is hashing: {early:?}");
        drop(others);
        // The wait changed nothing about the answer.
        assert_eq!(checking.await.unwrap(), PasswordCheck::Valid);
        assert!(hashing.await.is_ok());
    }

    #[tokio::test]
    async fn an_abandoned_hash_keeps_its_turn_until_it_ends() {
        let (started, begun) = std::sync::mpsc::channel();
        let (finish, finished) = std::sync::mpsc::channel::<()>();
        let request = tokio::spawn(hashing(move || {
            started.send(()).unwrap();
            let _ = finished.recv();
        }));
        tokio::task::spawn_blocking(move || begun.recv().unwrap())
            .await
            .unwrap();
        request.abort();
        assert!(request.await.unwrap_err().is_cancelled());

        let early = tokio::time::timeout(Duration::from_millis(300), all_turns()).await;
        assert!(early.is_err(), "its hash is still running");
        finish.send(()).unwrap();
        drop(all_turns().await);
    }

    #[tokio::test]
    async fn a_check_that_breaks_off_is_no_wrong_password() {
        assert!(hashing(|| panic!("the hash broke off")).await.is_err());
        // And it gave its turn back.
        drop(all_turns().await);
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
    fn mailed_codes_bind_to_account_and_session() {
        let keys = Keys::derive("a secret that is long enough for tests");
        let code = mail_code().unwrap();
        assert_eq!(code.len(), 8);
        assert_eq!(normalize_mail_code(&code).as_deref(), Some(code.as_str()));
        let (account, session) = (Id::from_raw(7), Id::from_raw(9));
        let stored = keys.mail_code_mac(account, session, &code);
        assert!(keys.mail_code_matches(account, session, &code, &stored));
        assert!(!keys.mail_code_matches(account, Id::from_raw(10), &code, &stored));
        assert!(!keys.mail_code_matches(Id::from_raw(8), session, &code, &stored));
        assert!(!keys.mail_code_matches(account, session, "00000000", &stored));
        assert_eq!(
            normalize_mail_code("abcd-efgh").as_deref(),
            Some("ABCDEFGH")
        );
        assert_eq!(
            normalize_mail_code(" o1il 2345 ").as_deref(),
            Some("01112345")
        );
        for bad in ["", "ABCDEFG", "ABCDEFGHJ", "ABCDEFGU", "ABC!EFGH"] {
            assert_eq!(normalize_mail_code(bad), None, "{bad}");
        }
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
