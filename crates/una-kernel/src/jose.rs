//! JSON Web Signatures (RFC 7515) in their compact form, RS256 and ES256
//! only, through aws-lc-rs.
//!
//! - Signing: the tokens push services take (APNs' provider token, Google's
//!   service-account assertion, VAPID), with a [`SigningKey`] read from a
//!   PEM.
//! - Verifying: identity providers' id tokens, against the keys of their
//!   JWKS ([`Jwks`]), with [`verify_compact`] and then [`Claims::check`].
//!
//! What is refused, whatever a token's header says: `none` and every HMAC
//! algorithm, an algorithm that isn't the key's, an RSA key under 2048 bits,
//! and a header with `crit`. The header's `jku`, `x5u` and `jwk` are never
//! read: keys come only from the JWKS the caller fetched.

use anyhow::Context;
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{
    ECDSA_P256_SHA256_FIXED, ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair,
    RSA_PKCS1_2048_8192_SHA256, RSA_PKCS1_SHA256, RsaKeyPair, RsaPublicKeyComponents,
    UnparsedPublicKey,
};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use serde::Deserialize;
use serde_json::{Map, Value};

/// The longest token read, in bytes. Id tokens are a kilobyte or two.
pub const MAX_TOKEN_BYTES: usize = 16 * 1024;
/// The smallest RSA modulus accepted, in bits.
pub const MIN_RSA_BITS: usize = 2048;
/// The leeway [`Claims::check`] is usually given, in seconds: clocks differ.
pub const LEEWAY_SECS: i64 = 60;
/// The oldest `iat` [`Claims::check`] takes, in seconds: an id token is
/// for signing in now, and providers' last minutes to an hour.
pub const MAX_TOKEN_AGE_SECS: i64 = 24 * 3600;

/// The DER of the private key in a PEM (a `.p8` key, a service account's
/// `private_key`, a VAPID key): the `PRIVATE KEY` or `EC PRIVATE KEY`
/// block, so the `EC PARAMETERS` block OpenSSL writes before an EC key is
/// passed over.
pub fn pem_der(pem: &str) -> anyhow::Result<Vec<u8>> {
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
pub enum SigningKey {
    Es256(EcdsaKeyPair),
    Rs256(RsaKeyPair),
}

impl SigningKey {
    /// An ES256 key from a PKCS#8 PEM (Apple's `.p8`).
    pub fn es256(pem: &str) -> anyhow::Result<Self> {
        let der = pem_der(pem)?;
        let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &der)
            .map_err(|e| anyhow::anyhow!("the key isn't a PKCS#8 P-256 key: {e}"))?;
        Ok(Self::Es256(key))
    }

    /// An ES256 key from DER: PKCS#8, or SEC1's `EC PRIVATE KEY`.
    pub fn es256_der(der: &[u8]) -> anyhow::Result<Self> {
        let key = EcdsaKeyPair::from_private_key_der(&ECDSA_P256_SHA256_FIXED_SIGNING, der)
            .map_err(|e| anyhow::anyhow!("the key isn't a P-256 private key: {e}"))?;
        Ok(Self::Es256(key))
    }

    /// An ES256 key from its 32-byte private scalar, as web push tools
    /// print VAPID keys.
    pub fn es256_raw(scalar: &[u8]) -> anyhow::Result<Self> {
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
    pub fn es256_public(&self) -> Option<Vec<u8>> {
        match self {
            Self::Es256(key) => Some(key.public_key().as_ref().to_vec()),
            Self::Rs256(_) => None,
        }
    }

    /// An RS256 key from a PKCS#8 PEM (a Google service account's).
    pub fn rs256(pem: &str) -> anyhow::Result<Self> {
        let der = pem_der(pem)?;
        let key = RsaKeyPair::from_pkcs8(&der)
            .map_err(|e| anyhow::anyhow!("the key isn't a PKCS#8 RSA key: {e}"))?;
        Ok(Self::Rs256(key))
    }

    pub fn alg(&self) -> Alg {
        match self {
            Self::Es256(_) => Alg::Es256,
            Self::Rs256(_) => Alg::Rs256,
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
    pub fn token(&self, kid: Option<&str>, claims: &Value) -> anyhow::Result<String> {
        let mut header = serde_json::json!({ "alg": self.alg().name(), "typ": "JWT" });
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

/// A signature algorithm this module signs and verifies with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Alg {
    /// RSASSA-PKCS1-v1_5 with SHA-256.
    Rs256,
    /// ECDSA on P-256 with SHA-256.
    Es256,
}

impl Alg {
    pub fn name(self) -> &'static str {
        match self {
            Self::Rs256 => "RS256",
            Self::Es256 => "ES256",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "RS256" => Some(Self::Rs256),
            "ES256" => Some(Self::Es256),
            _ => None,
        }
    }
}

/// Why a token was refused. [`JoseError::code`] names it in a word.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum JoseError {
    #[error("the token is malformed: {0}")]
    Malformed(&'static str),
    /// `none`, an HMAC algorithm, or one the caller didn't allow.
    #[error("the algorithm is refused")]
    AlgorithmRefused,
    /// No key of the JWKS has the token's `kid`, and none goes without
    /// one; or the JWKS has no key. Worth fetching the JWKS again.
    #[error("no key fits the token")]
    UnknownKey,
    /// The key the token names is of another type than its algorithm, or
    /// is bound to another algorithm.
    #[error("the key is not for this algorithm")]
    WrongKeyType,
    #[error("the signature does not verify")]
    BadSignature,
    #[error("the issuer is not the one expected")]
    WrongIssuer,
    #[error("the token is not for this client")]
    WrongAudience,
    #[error("the token was issued to another party")]
    WrongAuthorizedParty,
    /// Past its `exp`, or issued more than [`MAX_TOKEN_AGE_SECS`] ago.
    #[error("the token has expired")]
    Expired,
    #[error("the token is not valid yet")]
    NotYetValid,
    #[error("the token was issued in the future")]
    IssuedInFuture,
    #[error("the nonce is not the one sent")]
    NonceMismatch,
    #[error("the token names no subject")]
    NoSubject,
}

impl JoseError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Malformed(_) => "malformed",
            Self::AlgorithmRefused => "alg_refused",
            Self::UnknownKey => "unknown_key",
            Self::WrongKeyType => "wrong_key_type",
            Self::BadSignature => "bad_signature",
            Self::WrongIssuer => "wrong_issuer",
            Self::WrongAudience => "wrong_audience",
            Self::WrongAuthorizedParty => "wrong_azp",
            Self::Expired => "expired",
            Self::NotYetValid => "not_yet_valid",
            Self::IssuedInFuture => "issued_in_future",
            Self::NonceMismatch => "nonce_mismatch",
            Self::NoSubject => "no_subject",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PublicKey {
    /// The modulus and exponent, big-endian without leading zeros.
    Rsa { n: Vec<u8>, e: Vec<u8> },
    /// The uncompressed point.
    P256(Vec<u8>),
}

/// A public key of a JWKS that this module can verify with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Jwk {
    pub kid: Option<String>,
    /// The algorithm the key is bound to, when the JWKS says.
    pub alg: Option<Alg>,
    /// The issuer the key signs for, when the JWKS says (Microsoft's
    /// `issuer` member, with `{tenantid}` for its shared keys): a token
    /// it signed must name it.
    pub issuer: Option<String>,
    key: PublicKey,
}

impl Jwk {
    /// Whether the key is of `alg`'s type and not bound to another one.
    fn fits(&self, alg: Alg) -> bool {
        let typed = matches!(
            (&self.key, alg),
            (PublicKey::Rsa { .. }, Alg::Rs256) | (PublicKey::P256(_), Alg::Es256)
        );
        typed && self.alg.is_none_or(|bound| bound == alg)
    }

    fn verifies(&self, alg: Alg, signed: &[u8], signature: &[u8]) -> bool {
        match (&self.key, alg) {
            (PublicKey::Rsa { n, e }, Alg::Rs256) => RsaPublicKeyComponents { n, e }
                .verify(&RSA_PKCS1_2048_8192_SHA256, signed, signature)
                .is_ok(),
            (PublicKey::P256(point), Alg::Es256) => {
                UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, point)
                    .verify(signed, signature)
                    .is_ok()
            }
            _ => false,
        }
    }
}

#[derive(Deserialize)]
struct RawJwk {
    kty: Option<String>,
    kid: Option<String>,
    alg: Option<String>,
    issuer: Option<String>,
    #[serde(rename = "use")]
    use_: Option<String>,
    n: Option<String>,
    e: Option<String>,
    crv: Option<String>,
    x: Option<String>,
    y: Option<String>,
}

fn b64(text: Option<&str>) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(text?.trim_end_matches('=')).ok()
}

fn without_leading_zeros(mut bytes: Vec<u8>) -> Vec<u8> {
    let zeros = bytes.iter().take_while(|b| **b == 0).count();
    bytes.drain(..zeros);
    bytes
}

impl RawJwk {
    /// The key, unless it is of a type or size this module doesn't verify
    /// with, or isn't for signatures.
    fn usable(self) -> Option<Jwk> {
        if self.use_.as_deref().is_some_and(|u| u != "sig") {
            return None;
        }
        // A key bound to an algorithm this module doesn't know (RS384,
        // PS256, HS256 ...) is for that one only.
        let alg = match self.alg.as_deref() {
            None => None,
            Some(name) => Some(Alg::parse(name)?),
        };
        let key = match self.kty.as_deref()? {
            "RSA" => {
                let n = without_leading_zeros(b64(self.n.as_deref())?);
                let e = without_leading_zeros(b64(self.e.as_deref())?);
                let bits = n.len() * 8 - n.first()?.leading_zeros() as usize;
                if !(MIN_RSA_BITS..=8192).contains(&bits) || e.is_empty() {
                    return None;
                }
                PublicKey::Rsa { n, e }
            }
            "EC" if self.crv.as_deref() == Some("P-256") => {
                let x = b64(self.x.as_deref())?;
                let y = b64(self.y.as_deref())?;
                if x.len() != 32 || y.len() != 32 {
                    return None;
                }
                let mut point = Vec::with_capacity(65);
                point.push(4);
                point.extend_from_slice(&x);
                point.extend_from_slice(&y);
                PublicKey::P256(point)
            }
            _ => return None,
        };
        let jwk = Jwk {
            kid: self.kid,
            alg,
            issuer: self.issuer,
            key,
        };
        match jwk.alg {
            Some(alg) if !jwk.fits(alg) => None,
            _ => Some(jwk),
        }
    }
}

/// The keys of a JWK Set (RFC 7517) that this module can verify with:
/// RSA keys of 2048 to 8192 bits and P-256 keys, for signatures. Others are
/// left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Jwks {
    keys: Vec<Jwk>,
}

impl Jwks {
    /// Reads a JWKS document (`{"keys": [...]}`).
    pub fn parse(document: &Value) -> Result<Self, JoseError> {
        let keys = document
            .get("keys")
            .and_then(Value::as_array)
            .ok_or(JoseError::Malformed("a JWKS has keys"))?;
        Ok(Self {
            keys: keys
                .iter()
                .filter_map(|k| serde_json::from_value::<RawJwk>(k.clone()).ok())
                .filter_map(RawJwk::usable)
                .collect(),
        })
    }

    pub fn keys(&self) -> &[Jwk] {
        &self.keys
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Whether a key has `kid`.
    pub fn has(&self, kid: &str) -> bool {
        self.keys.iter().any(|k| k.kid.as_deref() == Some(kid))
    }

    /// Whether a token naming `kid` (or none) finds keys to try here
    /// ([`verify_compact`]); when not, the JWKS is worth fetching again.
    pub fn may_verify(&self, kid: Option<&str>) -> bool {
        match kid {
            Some(kid) => self
                .keys
                .iter()
                .any(|k| k.kid.is_none() || k.kid.as_deref() == Some(kid)),
            None => !self.keys.is_empty(),
        }
    }

    /// The keys a token with this header is tried with: those with its
    /// `kid`, or when none has it, those without a kid (a provider may
    /// publish its key unnamed and still name it in tokens); every key
    /// for a token that names none. Only keys of `alg`'s type that aren't
    /// bound to another algorithm.
    fn candidates(&self, header: &Header, alg: Alg) -> Result<Vec<&Jwk>, JoseError> {
        let named: Vec<&Jwk> = match &header.kid {
            Some(kid) => {
                let named: Vec<&Jwk> = self
                    .keys
                    .iter()
                    .filter(|k| k.kid.as_deref() == Some(kid.as_str()))
                    .collect();
                if named.is_empty() {
                    self.keys.iter().filter(|k| k.kid.is_none()).collect()
                } else {
                    named
                }
            }
            None => self.keys.iter().collect(),
        };
        if named.is_empty() {
            return Err(JoseError::UnknownKey);
        }
        let fitting: Vec<&Jwk> = named.into_iter().filter(|k| k.fits(alg)).collect();
        if fitting.is_empty() {
            return Err(JoseError::WrongKeyType);
        }
        Ok(fitting)
    }
}

/// What a token's header says. Nothing else in it is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    pub alg: String,
    pub kid: Option<String>,
    pub typ: Option<String>,
}

fn part(text: &str) -> Result<Map<String, Value>, JoseError> {
    let bytes = URL_SAFE_NO_PAD
        .decode(text)
        .map_err(|_| JoseError::Malformed("not base64url"))?;
    match serde_json::from_slice(&bytes) {
        Ok(Value::Object(map)) => Ok(map),
        _ => Err(JoseError::Malformed("not a JSON object")),
    }
}

fn split(token: &str) -> Result<[&str; 3], JoseError> {
    if token.len() > MAX_TOKEN_BYTES {
        return Err(JoseError::Malformed("too long"));
    }
    let mut parts = token.split('.');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(h), Some(p), Some(s), None) => Ok([h, p, s]),
        _ => Err(JoseError::Malformed("not three parts")),
    }
}

/// A token's header, read before its signature is checked: its `kid` says
/// whether the JWKS held has the key.
pub fn header(token: &str) -> Result<Header, JoseError> {
    let [header, _, _] = split(token)?;
    let header = part(header)?;
    if header.contains_key("crit") {
        return Err(JoseError::Malformed("crit"));
    }
    let text = |name: &str| header.get(name).and_then(Value::as_str).map(str::to_owned);
    Ok(Header {
        alg: text("alg").ok_or(JoseError::Malformed("no alg"))?,
        kid: text("kid"),
        typ: text("typ"),
    })
}

/// A token whose signature checked out.
#[derive(Debug, Clone)]
pub struct Verified {
    pub header: Header,
    pub claims: Claims,
    /// The key that verified it, whose `issuer` a caller may hold the
    /// token's `iss` to.
    pub key: Jwk,
}

/// Checks `token`'s signature with a key of `jwks`, by an algorithm of
/// `allowed`. Its claims are read, not yet checked: see [`Claims::check`].
pub fn verify_compact(token: &str, jwks: &Jwks, allowed: &[Alg]) -> Result<Verified, JoseError> {
    let [encoded_header, payload, signature] = split(token)?;
    let header = header(token)?;
    let alg = Alg::parse(&header.alg)
        .filter(|alg| allowed.contains(alg))
        .ok_or(JoseError::AlgorithmRefused)?;
    let candidates = jwks.candidates(&header, alg)?;
    let signature = URL_SAFE_NO_PAD
        .decode(signature)
        .map_err(|_| JoseError::Malformed("not base64url"))?;
    let signed = &token[..encoded_header.len() + 1 + payload.len()];
    let key = candidates
        .into_iter()
        .find(|key| key.verifies(alg, signed.as_bytes(), &signature))
        .ok_or(JoseError::BadSignature)?;
    let claims = Claims::from_map(part(payload)?)?;
    Ok(Verified {
        header,
        claims,
        key: key.clone(),
    })
}

/// The registered claims of a token, and all of them as they came.
#[derive(Debug, Clone, PartialEq)]
pub struct Claims {
    pub iss: Option<String>,
    pub sub: Option<String>,
    /// `aud`, a string or an array of them.
    pub aud: Vec<String>,
    pub azp: Option<String>,
    pub exp: Option<i64>,
    pub nbf: Option<i64>,
    pub iat: Option<i64>,
    /// When the person last signed in at the issuer (OpenID Connect's
    /// `auth_time`), which a client that sends `max_age` checks.
    pub auth_time: Option<i64>,
    pub nonce: Option<String>,
    pub all: Map<String, Value>,
}

/// What [`Claims::check`] holds a token to.
#[derive(Debug, Clone, Copy)]
pub struct Expected<'a> {
    /// `iss`, exactly.
    pub issuer: &'a str,
    /// The client ids a token may be for: its `aud` must hold one of
    /// them and nothing else, and an `azp`, when it has one, must be one
    /// of them too.
    pub audiences: &'a [&'a str],
    /// Seconds since the epoch.
    pub now: i64,
    /// Seconds a clock may be off by.
    pub leeway: i64,
    /// The nonce sent with the request, when one was: the token must
    /// carry it. An empty one matches nothing.
    pub nonce: Option<&'a str>,
}

fn number(value: Option<&Value>) -> Result<Option<i64>, JoseError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f as i64))
            .map(Some)
            .ok_or(JoseError::Malformed("a time is a number")),
        Some(_) => Err(JoseError::Malformed("a time is a number")),
    }
}

impl Claims {
    /// Reads a payload's registered claims; one of the wrong type makes it
    /// malformed.
    pub fn from_map(all: Map<String, Value>) -> Result<Self, JoseError> {
        let text = |name: &'static str| -> Result<Option<String>, JoseError> {
            match all.get(name) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(s)) => Ok(Some(s.clone())),
                Some(_) => Err(JoseError::Malformed(name)),
            }
        };
        let aud = match all.get("aud") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::String(one)) => vec![one.clone()],
            Some(Value::Array(many)) => many
                .iter()
                .map(|a| a.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
                .ok_or(JoseError::Malformed("aud"))?,
            Some(_) => return Err(JoseError::Malformed("aud")),
        };
        Ok(Self {
            iss: text("iss")?,
            sub: text("sub")?,
            aud,
            azp: text("azp")?,
            exp: number(all.get("exp"))?,
            nbf: number(all.get("nbf"))?,
            iat: number(all.get("iat"))?,
            auth_time: number(all.get("auth_time"))?,
            nonce: text("nonce")?,
            all,
        })
    }

    /// Holds the claims to `expected`, as OpenID Connect Core 3.1.3.7 says
    /// for an id token: the issuer exactly; audiences all ours, none
    /// another party's; with several audiences an `azp`, and any `azp`
    /// ours; an `exp` not past; `nbf` and `iat` not ahead (each within the
    /// leeway), and `iat` given and no more than [`MAX_TOKEN_AGE_SECS`]
    /// ago; the nonce sent; and a subject.
    pub fn check(&self, expected: &Expected<'_>) -> Result<(), JoseError> {
        if self.iss.as_deref() != Some(expected.issuer) {
            return Err(JoseError::WrongIssuer);
        }
        let ours = |aud: &str| expected.audiences.contains(&aud);
        if self.aud.is_empty() || !self.aud.iter().all(|a| ours(a)) {
            return Err(JoseError::WrongAudience);
        }
        match &self.azp {
            Some(azp) if !ours(azp) => return Err(JoseError::WrongAuthorizedParty),
            None if self.aud.len() > 1 => return Err(JoseError::WrongAuthorizedParty),
            _ => {}
        }
        let exp = self.exp.ok_or(JoseError::Malformed("no exp"))?;
        if expected.now > exp.saturating_add(expected.leeway) {
            return Err(JoseError::Expired);
        }
        if self
            .nbf
            .is_some_and(|nbf| nbf > expected.now.saturating_add(expected.leeway))
        {
            return Err(JoseError::NotYetValid);
        }
        let iat = self.iat.ok_or(JoseError::Malformed("no iat"))?;
        if iat > expected.now.saturating_add(expected.leeway) {
            return Err(JoseError::IssuedInFuture);
        }
        if iat < expected.now.saturating_sub(MAX_TOKEN_AGE_SECS) {
            return Err(JoseError::Expired);
        }
        if let Some(nonce) = expected.nonce {
            let matches = match self.nonce.as_deref() {
                Some(sent) => {
                    !nonce.is_empty() && constant_time_eq(sent.as_bytes(), nonce.as_bytes())
                }
                None => false,
            };
            if !matches {
                return Err(JoseError::NonceMismatch);
            }
        }
        if self.sub.as_deref().is_none_or(str::is_empty) {
            return Err(JoseError::NoSubject);
        }
        Ok(())
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use aws_lc_rs::rsa::KeySize;
    use serde_json::json;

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
        let key = SigningKey::es256_der(&der).unwrap();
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
        let key = SigningKey::es256(&one_line).unwrap();
        let token = key
            .token(Some("KEYID12345"), &serde_json::json!({ "iss": "T" }))
            .unwrap();
        assert_eq!(token.split('.').count(), 3);
    }

    /// A signing key and its JWK.
    struct Signer {
        key: SigningKey,
        jwk: Value,
    }

    /// The modulus and exponent of a PKCS#1 `RSAPublicKey` in DER.
    fn rsa_components(der: &[u8]) -> (Vec<u8>, Vec<u8>) {
        fn element(der: &[u8], tag: u8) -> (&[u8], &[u8]) {
            assert_eq!(der[0], tag);
            let (len, at) = match der[1] {
                short if short < 0x80 => (short as usize, 2),
                long => {
                    let n = (long & 0x7f) as usize;
                    let len = der[2..2 + n]
                        .iter()
                        .fold(0usize, |acc, b| acc << 8 | *b as usize);
                    (len, 2 + n)
                }
            };
            (&der[at..at + len], &der[at + len..])
        }
        let (sequence, _) = element(der, 0x30);
        let (n, rest) = element(sequence, 0x02);
        let (e, _) = element(rest, 0x02);
        (without_leading_zeros(n.to_vec()), e.to_vec())
    }

    fn rsa(kid: &str) -> Signer {
        let pair = RsaKeyPair::generate(KeySize::Rsa2048).unwrap();
        let (n, e) = rsa_components(pair.public_key().as_ref());
        let jwk = json!({
            "kty": "RSA", "kid": kid, "use": "sig", "alg": "RS256",
            "n": URL_SAFE_NO_PAD.encode(&n), "e": URL_SAFE_NO_PAD.encode(&e),
        });
        Signer {
            key: SigningKey::Rs256(pair),
            jwk,
        }
    }

    fn ec(kid: &str) -> Signer {
        let key = SigningKey::es256(&p8()).unwrap();
        let point = key.es256_public().unwrap();
        let jwk = json!({
            "kty": "EC", "kid": kid, "crv": "P-256",
            "x": URL_SAFE_NO_PAD.encode(&point[1..33]), "y": URL_SAFE_NO_PAD.encode(&point[33..]),
        });
        Signer { key, jwk }
    }

    fn jwks(keys: &[&Value]) -> Jwks {
        Jwks::parse(&json!({ "keys": keys })).unwrap()
    }

    const BOTH: &[Alg] = &[Alg::Rs256, Alg::Es256];

    fn claims() -> Value {
        json!({ "iss": "https://issuer.example", "sub": "248289761001", "aud": "client-1",
                "exp": 1_000_100, "iat": 1_000_000, "nonce": "n-0S6_WzA2Mj" })
    }

    fn expected() -> Expected<'static> {
        Expected {
            issuer: "https://issuer.example",
            audiences: &["client-1", "client-ios"],
            now: 1_000_050,
            leeway: LEEWAY_SECS,
            nonce: Some("n-0S6_WzA2Mj"),
        }
    }

    /// A token with this header and payload, signed by `key`.
    fn forged(header: &Value, payload: &Value, sign: impl Fn(&[u8]) -> Vec<u8>) -> String {
        let input = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(header.to_string()),
            URL_SAFE_NO_PAD.encode(payload.to_string())
        );
        let signature = sign(input.as_bytes());
        format!("{input}.{}", URL_SAFE_NO_PAD.encode(signature))
    }

    #[test]
    fn rs256_and_es256_tokens_verify() {
        let (r, e) = (rsa("r1"), ec("e1"));
        let keys = jwks(&[&r.jwk, &e.jwk]);
        for signer in [&r, &e] {
            let kid = signer.jwk["kid"].as_str().unwrap();
            let token = signer.key.token(Some(kid), &claims()).unwrap();
            let verified = verify_compact(&token, &keys, BOTH).unwrap();
            assert_eq!(verified.header.kid.as_deref(), Some(kid));
            assert_eq!(verified.claims.sub.as_deref(), Some("248289761001"));
            verified.claims.check(&expected()).unwrap();
        }
        // A token naming no key is tried with each that fits.
        let token = r.key.token(None, &claims()).unwrap();
        verify_compact(&token, &jwks(&[&r.jwk]), BOTH).unwrap();
        let other = rsa("r2");
        let verified = verify_compact(&token, &jwks(&[&other.jwk, &e.jwk, &r.jwk]), BOTH).unwrap();
        assert_eq!(verified.key.kid.as_deref(), Some("r1"));
        assert_eq!(
            verify_compact(&token, &jwks(&[&other.jwk]), BOTH).unwrap_err(),
            JoseError::BadSignature
        );
        assert_eq!(
            verify_compact(&token, &jwks(&[]), BOTH).unwrap_err(),
            JoseError::UnknownKey
        );
        // An algorithm the caller didn't allow.
        let token = r.key.token(Some("r1"), &claims()).unwrap();
        assert_eq!(
            verify_compact(&token, &keys, &[Alg::Es256]).unwrap_err(),
            JoseError::AlgorithmRefused
        );
    }

    #[test]
    fn alg_none_is_refused() {
        let r = rsa("r1");
        let keys = jwks(&[&r.jwk]);
        for alg in ["none", "None", "NONE"] {
            let token = forged(&json!({ "alg": alg, "kid": "r1" }), &claims(), |_| {
                Vec::new()
            });
            assert_eq!(
                verify_compact(&token, &keys, BOTH).unwrap_err(),
                JoseError::AlgorithmRefused,
                "{alg}"
            );
        }
    }

    #[test]
    fn hs256_keyed_with_the_rsa_modulus_is_refused() {
        use aws_lc_rs::hmac;
        let r = rsa("r1");
        let keys = jwks(&[&r.jwk]);
        let n = URL_SAFE_NO_PAD
            .decode(r.jwk["n"].as_str().unwrap())
            .unwrap();
        let token = forged(
            &json!({ "alg": "HS256", "kid": "r1" }),
            &claims(),
            |input| {
                hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, &n), input)
                    .as_ref()
                    .to_vec()
            },
        );
        assert_eq!(
            verify_compact(&token, &keys, BOTH).unwrap_err(),
            JoseError::AlgorithmRefused
        );
    }

    #[test]
    fn an_rs256_header_naming_an_ec_key_is_refused() {
        let (r, e) = (rsa("r1"), ec("e1"));
        let keys = jwks(&[&e.jwk]);
        let token = forged(
            &json!({ "alg": "RS256", "kid": "e1" }),
            &claims(),
            |input| r.key.sign(input).unwrap(),
        );
        assert_eq!(
            verify_compact(&token, &keys, BOTH).unwrap_err(),
            JoseError::WrongKeyType
        );
        // An RSA key bound to RS256 isn't used for anything else either.
        let mut bound = r.jwk.clone();
        bound["alg"] = json!("ES256");
        assert!(jwks(&[&bound]).is_empty());
    }

    #[test]
    fn a_tampered_payload_is_refused() {
        let e = ec("e1");
        let keys = jwks(&[&e.jwk]);
        let token = e.key.token(Some("e1"), &claims()).unwrap();
        let [header, _, signature] = split(&token).unwrap();
        let mut changed = claims();
        changed["sub"] = json!("someone-else");
        let tampered = format!(
            "{header}.{}.{signature}",
            URL_SAFE_NO_PAD.encode(changed.to_string())
        );
        assert_eq!(
            verify_compact(&tampered, &keys, BOTH).unwrap_err(),
            JoseError::BadSignature
        );
    }

    #[test]
    fn keys_without_a_kid_or_sharing_one_are_each_tried() {
        // A provider publishing its key unnamed and naming it in tokens.
        let r = rsa("r1");
        let mut unnamed = r.jwk.clone();
        unnamed.as_object_mut().unwrap().remove("kid");
        let keys = jwks(&[&unnamed]);
        let token = r.key.token(Some("rotated-name"), &claims()).unwrap();
        verify_compact(&token, &keys, BOTH).unwrap();
        assert!(keys.may_verify(Some("rotated-name")));
        // Named keys come first: an unnamed one isn't tried for a kid
        // another key has.
        let other = rsa("r2");
        let token = r.key.token(Some("r2"), &claims()).unwrap();
        assert_eq!(
            verify_compact(&token, &jwks(&[&other.jwk, &unnamed]), BOTH).unwrap_err(),
            JoseError::BadSignature
        );
        // Two keys under one kid: the one that verifies.
        let mut same = other.jwk.clone();
        same["kid"] = json!("r1");
        let token = r.key.token(Some("r1"), &claims()).unwrap();
        verify_compact(&token, &jwks(&[&same, &r.jwk]), BOTH).unwrap();
        assert!(!jwks(&[&r.jwk]).may_verify(Some("r9")));
        assert!(!jwks(&[]).may_verify(None));
    }

    #[test]
    fn keys_for_encryption_or_another_algorithm_are_left_out() {
        let r = rsa("r1");
        let mut enc = r.jwk.clone();
        enc["use"] = json!("enc");
        let mut ps = r.jwk.clone();
        ps["alg"] = json!("PS256");
        let mut hs = r.jwk.clone();
        hs["alg"] = json!("HS256");
        assert!(jwks(&[&enc, &ps, &hs]).is_empty());
        let token = r.key.token(Some("r1"), &claims()).unwrap();
        assert_eq!(
            verify_compact(&token, &jwks(&[&enc, &ps]), BOTH).unwrap_err(),
            JoseError::UnknownKey
        );
    }

    #[test]
    fn a_keys_issuer_is_read() {
        let e = ec("e1");
        let mut jwk = e.jwk.clone();
        jwk["issuer"] = json!("https://login.example/{tenantid}/v2.0");
        let token = e.key.token(Some("e1"), &claims()).unwrap();
        let verified = verify_compact(&token, &jwks(&[&jwk]), BOTH).unwrap();
        assert_eq!(
            verified.key.issuer.as_deref(),
            Some("https://login.example/{tenantid}/v2.0")
        );
        let verified = verify_compact(&token, &jwks(&[&e.jwk]), BOTH).unwrap();
        assert_eq!(verified.key.issuer, None);
    }

    #[test]
    fn an_unknown_kid_is_refused() {
        let e = ec("e1");
        let token = e.key.token(Some("e2"), &claims()).unwrap();
        assert_eq!(
            verify_compact(&token, &jwks(&[&e.jwk]), BOTH).unwrap_err(),
            JoseError::UnknownKey
        );
        assert!(jwks(&[&e.jwk]).has("e1"));
        assert!(!jwks(&[&e.jwk]).has("e2"));
    }

    #[test]
    fn an_rsa_key_under_2048_bits_is_refused() {
        // A 1024-bit modulus: its top bit set, 128 bytes.
        let mut n = vec![0xc5; 128];
        n[127] |= 1;
        let small =
            json!({ "kty": "RSA", "kid": "small", "n": URL_SAFE_NO_PAD.encode(&n), "e": "AQAB" });
        assert!(jwks(&[&small]).is_empty());
        // A 2048-bit one with a leading zero byte is read as 2048 bits.
        let r = rsa("r1");
        let mut padded = vec![0];
        padded.extend(
            URL_SAFE_NO_PAD
                .decode(r.jwk["n"].as_str().unwrap())
                .unwrap(),
        );
        let mut jwk = r.jwk.clone();
        jwk["n"] = json!(URL_SAFE_NO_PAD.encode(&padded));
        let keys = jwks(&[&jwk]);
        let token = r.key.token(Some("r1"), &claims()).unwrap();
        verify_compact(&token, &keys, BOTH).unwrap();
        // So a token naming the small key finds none.
        let token = forged(
            &json!({ "alg": "RS256", "kid": "small" }),
            &claims(),
            |input| r.key.sign(input).unwrap(),
        );
        assert_eq!(
            verify_compact(&token, &jwks(&[&small, &r.jwk]), BOTH).unwrap_err(),
            JoseError::UnknownKey
        );
    }

    #[test]
    fn keys_in_the_header_are_never_used_and_crit_is_refused() {
        let (r, attacker) = (rsa("r1"), rsa("r1"));
        let keys = jwks(&[&r.jwk]);
        let token = forged(
            &json!({ "alg": "RS256", "kid": "r1", "jwk": attacker.jwk, "jku": "https://evil.example/jwks" }),
            &claims(),
            |input| attacker.key.sign(input).unwrap(),
        );
        assert_eq!(
            verify_compact(&token, &keys, BOTH).unwrap_err(),
            JoseError::BadSignature
        );
        let token = forged(
            &json!({ "alg": "RS256", "kid": "r1", "crit": ["exp"] }),
            &claims(),
            |input| r.key.sign(input).unwrap(),
        );
        assert_eq!(
            verify_compact(&token, &keys, BOTH).unwrap_err(),
            JoseError::Malformed("crit")
        );
        assert!(matches!(
            verify_compact("a.b", &keys, BOTH),
            Err(JoseError::Malformed(_))
        ));
    }

    fn checked(change: impl FnOnce(&mut Value)) -> Result<(), JoseError> {
        let mut payload = claims();
        change(&mut payload);
        let Value::Object(map) = payload else {
            unreachable!()
        };
        Claims::from_map(map)?.check(&expected())
    }

    #[test]
    fn times_are_held_to_the_leeway() {
        checked(|_| {}).unwrap();
        // Expired, but within the minute's leeway.
        checked(|c| c["exp"] = json!(1_000_000)).unwrap();
        assert_eq!(
            checked(|c| c["exp"] = json!(999_989)).unwrap_err(),
            JoseError::Expired
        );
        assert_eq!(
            checked(|c| c["nbf"] = json!(1_000_111)).unwrap_err(),
            JoseError::NotYetValid
        );
        assert_eq!(
            checked(|c| c["iat"] = json!(1_000_111)).unwrap_err(),
            JoseError::IssuedInFuture
        );
        checked(|c| c["iat"] = json!(1_000_100)).unwrap();
        // iat is required, and no more than a day old.
        assert_eq!(
            checked(|c| {
                c.as_object_mut().unwrap().remove("iat");
            })
            .unwrap_err(),
            JoseError::Malformed("no iat")
        );
        assert_eq!(
            checked(|c| {
                c["iat"] = json!(1_000_050 - MAX_TOKEN_AGE_SECS - 1);
                c["exp"] = json!(2_000_000);
            })
            .unwrap_err(),
            JoseError::Expired
        );
        checked(|c| c["iat"] = json!(1_000_050 - MAX_TOKEN_AGE_SECS)).unwrap();
        assert_eq!(
            checked(|c| {
                c.as_object_mut().unwrap().remove("exp");
            })
            .unwrap_err(),
            JoseError::Malformed("no exp")
        );
        assert_eq!(
            checked(|c| c["exp"] = json!("tomorrow")).unwrap_err(),
            JoseError::Malformed("a time is a number")
        );
    }

    #[test]
    fn audiences_and_the_authorized_party_are_ours() {
        // Several audiences, all ours, with one of them as azp.
        checked(|c| {
            c["aud"] = json!(["client-ios", "client-1"]);
            c["azp"] = json!("client-1");
        })
        .unwrap();
        // An audience we don't trust beside ours, whatever azp says.
        assert_eq!(
            checked(|c| {
                c["aud"] = json!(["other", "client-1"]);
                c["azp"] = json!("client-1");
            })
            .unwrap_err(),
            JoseError::WrongAudience
        );
        assert_eq!(
            checked(|c| c["aud"] = json!([])).unwrap_err(),
            JoseError::WrongAudience
        );
        // Several audiences, and azp another's.
        assert_eq!(
            checked(|c| {
                c["aud"] = json!(["client-1", "client-ios"]);
                c["azp"] = json!("other");
            })
            .unwrap_err(),
            JoseError::WrongAuthorizedParty
        );
        // Several audiences and no azp.
        assert_eq!(
            checked(|c| c["aud"] = json!(["client-1", "client-ios"])).unwrap_err(),
            JoseError::WrongAuthorizedParty
        );
        // A native client's token: aud the web client, azp the app's.
        checked(|c| c["azp"] = json!("client-ios")).unwrap();
        assert_eq!(
            checked(|c| c["aud"] = json!("someone-else")).unwrap_err(),
            JoseError::WrongAudience
        );
        assert_eq!(
            checked(|c| c["iss"] = json!("https://issuer.example/")).unwrap_err(),
            JoseError::WrongIssuer
        );
    }

    #[test]
    fn the_nonce_and_a_subject_are_required() {
        assert_eq!(
            checked(|c| c["nonce"] = json!("another")).unwrap_err(),
            JoseError::NonceMismatch
        );
        assert_eq!(
            checked(|c| {
                c.as_object_mut().unwrap().remove("nonce");
            })
            .unwrap_err(),
            JoseError::NonceMismatch
        );
        assert_eq!(
            checked(|c| c["sub"] = json!("")).unwrap_err(),
            JoseError::NoSubject
        );
        // An empty nonce expected matches nothing, a token without one
        // least of all.
        let claims_of = |payload: Value| {
            let Value::Object(map) = payload else {
                unreachable!()
            };
            Claims::from_map(map).unwrap()
        };
        let mut without = claims();
        without.as_object_mut().unwrap().remove("nonce");
        let mut empty = claims();
        empty["nonce"] = json!("");
        for payload in [without.clone(), empty] {
            assert_eq!(
                claims_of(payload)
                    .check(&Expected {
                        nonce: Some(""),
                        ..expected()
                    })
                    .unwrap_err(),
                JoseError::NonceMismatch
            );
        }
        // No nonce expected, none needed.
        claims_of(without)
            .check(&Expected {
                nonce: None,
                ..expected()
            })
            .unwrap();
    }
}
