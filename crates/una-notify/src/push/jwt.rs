//! The signed tokens providers take: APNs a provider token signed with the
//! team's ES256 key, Google an assertion signed with the service account's
//! RS256 key, exchanged for an access token.

use std::time::{Duration, Instant};

use anyhow::Context;
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use ring::rand::SystemRandom;
use ring::signature::{
    ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, RSA_PKCS1_SHA256, RsaKeyPair,
};
use serde_json::Value;

/// The DER inside a PEM block (a `.p8` key, a service account's
/// `private_key`).
pub(crate) fn pem_der(pem: &str) -> anyhow::Result<Vec<u8>> {
    // A key given on one line, in an environment variable or a JSON
    // string, often has `\n` as text where its lines break.
    let pem = pem.replace("\\n", "\n");
    let body: String = pem
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("-----"))
        .collect();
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
        let key =
            EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &der, &SystemRandom::new())
                .map_err(|e| anyhow::anyhow!("the key isn't a PKCS#8 P-256 key: {e}"))?;
        Ok(Self::Es256(key))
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
                let mut signature = vec![0; key.public().modulus_len()];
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
