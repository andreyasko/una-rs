//! The signed tokens providers take: APNs a provider token signed with the
//! team's ES256 key, Google an assertion signed with the service account's
//! RS256 key, exchanged for an access token, and web push services a VAPID
//! token signed with the server's ES256 key.

use std::time::{Duration, Instant};

use anyhow::Context;
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{
    ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair, RSA_PKCS1_SHA256, RsaKeyPair,
};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use serde_json::Value;

/// The DER of the private key in a PEM (a `.p8` key, a service account's
/// `private_key`, a VAPID key): the `PRIVATE KEY` or `EC PRIVATE KEY`
/// block, so the `EC PARAMETERS` block OpenSSL writes before an EC key is
/// passed over.
pub(crate) fn pem_der(pem: &str) -> anyhow::Result<Vec<u8>> {
    // A key given on one line, in an environment variable or a JSON
    // string, often has `\n` as text where its lines break.
    let pem = pem.replace("\\n", "\n");
    let mut body = String::new();
    let mut inside = false;
    let mut found = false;
    for line in pem.lines().map(str::trim) {
        if let Some(label) = line.strip_prefix("-----BEGIN ") {
            inside = !found && label.trim_end_matches('-').ends_with("PRIVATE KEY");
        } else if line.starts_with("-----END ") {
            found |= inside;
            inside = false;
        } else if inside {
            body.push_str(line);
        }
    }
    anyhow::ensure!(found && !body.is_empty(), "the key isn't PEM");
    STANDARD
        .decode(body.as_bytes())
        .context("the key isn't PEM")
}

/// A signing key.
pub(crate) enum Key {
    Es256(EcdsaKeyPair),
    Rs256(RsaKeyPair),
}

impl Key {
    /// An ES256 key from a PKCS#8 PEM (Apple's `.p8`).
    pub(crate) fn es256(pem: &str) -> anyhow::Result<Self> {
        let der = pem_der(pem)?;
        let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &der)
            .map_err(|e| anyhow::anyhow!("the key isn't a PKCS#8 P-256 key: {e}"))?;
        Ok(Self::Es256(key))
    }

    /// An ES256 key from DER: PKCS#8, or SEC1's `EC PRIVATE KEY`.
    pub(crate) fn es256_der(der: &[u8]) -> anyhow::Result<Self> {
        let key = EcdsaKeyPair::from_private_key_der(&ECDSA_P256_SHA256_FIXED_SIGNING, der)
            .map_err(|e| anyhow::anyhow!("the key isn't a P-256 private key: {e}"))?;
        Ok(Self::Es256(key))
    }

    /// An ES256 key from its 32-byte private scalar, as web push tools
    /// print VAPID keys.
    pub(crate) fn es256_raw(scalar: &[u8]) -> anyhow::Result<Self> {
        use aws_lc_rs::agreement::{ECDH_P256, PrivateKey};
        let private = PrivateKey::from_private_key(&ECDH_P256, scalar)
            .map_err(|e| anyhow::anyhow!("the key isn't a P-256 private key: {e}"))?;
        let public = private
            .compute_public_key()
            .map_err(|_| anyhow::anyhow!("the key isn't a P-256 private key"))?;
        let key = EcdsaKeyPair::from_private_key_and_public_key(
            &ECDSA_P256_SHA256_FIXED_SIGNING,
            scalar,
            public.as_ref(),
        )
        .map_err(|e| anyhow::anyhow!("the key isn't a P-256 private key: {e}"))?;
        Ok(Self::Es256(key))
    }

    /// An ES256 key's public point, uncompressed (65 bytes).
    pub(crate) fn es256_public(&self) -> Option<Vec<u8>> {
        match self {
            Self::Es256(key) => Some(key.public_key().as_ref().to_vec()),
            Self::Rs256(_) => None,
        }
    }

    /// An RS256 key from a PKCS#8 PEM (a Google service account's).
    pub(crate) fn rs256(pem: &str) -> anyhow::Result<Self> {
        let der = pem_der(pem)?;
        let key = RsaKeyPair::from_pkcs8(&der)
            .map_err(|e| anyhow::anyhow!("the key isn't a PKCS#8 RSA key: {e}"))?;
        Ok(Self::Rs256(key))
    }

    fn alg(&self) -> &'static str {
        match self {
            Self::Es256(_) => "ES256",
            Self::Rs256(_) => "RS256",
        }
    }

    fn sign(&self, message: &[u8]) -> anyhow::Result<Vec<u8>> {
        let rng = SystemRandom::new();
        match self {
            Self::Es256(key) => Ok(key
                .sign(&rng, message)
                .map_err(|_| anyhow::anyhow!("signing failed"))?
                .as_ref()
                .to_vec()),
            Self::Rs256(key) => {
                let mut signature = vec![0; key.public_modulus_len()];
                key.sign(&RSA_PKCS1_SHA256, &rng, message, &mut signature)
                    .map_err(|_| anyhow::anyhow!("signing failed"))?;
                Ok(signature)
            }
        }
    }

    /// A compact JWS of `claims`, its header naming the key as `kid`.
    pub(crate) fn token(&self, kid: Option<&str>, claims: &Value) -> anyhow::Result<String> {
        let mut header = serde_json::json!({ "alg": self.alg(), "typ": "JWT" });
        if let Some(kid) = kid {
            header["kid"] = Value::from(kid);
        }
        let signing_input = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(&header)?),
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(claims)?)
        );
        let signature = self.sign(signing_input.as_bytes())?;
        Ok(format!(
            "{signing_input}.{}",
            URL_SAFE_NO_PAD.encode(signature)
        ))
    }
}

/// A bearer token kept until shortly before it expires.
#[derive(Default)]
pub(crate) struct Cached(std::sync::Mutex<Option<(String, Instant)>>);

impl Cached {
    pub(crate) fn get(&self) -> Option<String> {
        let held = self.0.lock().unwrap_or_else(|e| e.into_inner());
        held.as_ref()
            .filter(|(_, until)| Instant::now() < *until)
            .map(|(token, _)| token.clone())
    }

    pub(crate) fn set(&self, token: String, valid_for: Duration) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((token, Instant::now() + valid_for));
    }

    /// Forgets it, when the provider refused it.
    pub(crate) fn clear(&self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// Seconds since the epoch.
pub(crate) fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p8() -> String {
        let pkcs8 =
            EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())
                .unwrap();
        let body = STANDARD.encode(pkcs8.as_ref());
        let lines: Vec<&str> = body
            .as_bytes()
            .chunks(64)
            .map(|c| std::str::from_utf8(c).unwrap())
            .collect();
        format!(
            "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
            lines.join("\n")
        )
    }

    #[test]
    fn openssls_ec_key_with_its_parameters_first_is_read() {
        use aws_lc_rs::agreement::{ECDH_P256, PrivateKey};
        use aws_lc_rs::encoding::{AsDer, EcPrivateKeyRfc5915Der};
        let key = PrivateKey::generate(&ECDH_P256).unwrap();
        let sec1: EcPrivateKeyRfc5915Der<'static> = key.as_der().unwrap();
        let public = key.compute_public_key().unwrap();
        // As `openssl ecparam -name prime256v1 -genkey` writes it.
        let pem = format!(
            "-----BEGIN EC PARAMETERS-----\nBggqhkjOPQMBBw==\n-----END EC PARAMETERS-----\n\
             -----BEGIN EC PRIVATE KEY-----\n{}\n-----END EC PRIVATE KEY-----\n",
            STANDARD.encode(sec1.as_ref())
        );
        let der = pem_der(&pem).unwrap();
        assert_eq!(der, sec1.as_ref());
        let key = Key::es256_der(&der).unwrap();
        assert_eq!(key.es256_public().unwrap(), public.as_ref());
        // Without a key block, it's refused.
        assert!(
            pem_der("-----BEGIN EC PARAMETERS-----\nBggqhkjOPQMBBw==\n-----END EC PARAMETERS-----")
                .is_err()
        );
    }

    #[test]
    fn a_key_on_one_line_with_escaped_newlines_is_read() {
        let pem = p8();
        let one_line = pem.replace('\n', "\\n");
        assert!(!one_line.contains('\n'));
        assert_eq!(pem_der(&one_line).unwrap(), pem_der(&pem).unwrap());
        let key = Key::es256(&one_line).unwrap();
        let token = key
            .token(Some("KEYID12345"), &serde_json::json!({ "iss": "T" }))
            .unwrap();
        assert_eq!(token.split('.').count(), 3);
    }
}
