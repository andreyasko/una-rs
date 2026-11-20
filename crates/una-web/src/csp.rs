//! The app's Content Security Policy.
//!
//! Scripts are the build's own files: `script-src 'self'` with no nonce,
//! so the shell is the same bytes for everyone and stays cacheable. An
//! inline script, if the app ever needs one (a theme bootstrap), is allowed
//! by the hash the build writes into its manifest. Data a page carries goes
//! in `<script type="application/json">`, which runs nothing and needs
//! neither ([`crate::json_script`]).

use anyhow::bail;
use axum::http::HeaderValue;
use base64::Engine as _;

/// The policy for a server reached at `public_url`, whose build allows the
/// inline scripts of `script_hashes` (`sha256-<base64>`).
pub(crate) fn policy(public_url: &str, script_hashes: &[String]) -> anyhow::Result<HeaderValue> {
    let mut scripts = String::from("'self'");
    for hash in script_hashes {
        if !is_hash(hash) {
            bail!("{hash:?} is not a script hash (sha256-<base64>)");
        }
        scripts.push_str(&format!(" '{hash}'"));
    }
    // 'self' covers ws: and wss: on the page's own origin in browsers of
    // CSP 3; the socket's origin is named too for those that predate it.
    let mut connect = String::from("'self'");
    if let Some(socket) = socket_origin(public_url) {
        connect.push(' ');
        connect.push_str(&socket);
    }
    let policy = format!(
        "default-src 'self'; script-src {scripts}; style-src 'self'; \
         img-src 'self' data: blob: https:; media-src 'self' blob: https:; \
         connect-src {connect}; object-src 'none'; base-uri 'self'; \
         form-action 'self'; frame-ancestors 'none'"
    );
    Ok(HeaderValue::from_str(&policy)?)
}

fn is_hash(source: &str) -> bool {
    let Some((algorithm, digest)) = source.split_once('-') else {
        return false;
    };
    let length = match algorithm {
        "sha256" => 32,
        "sha384" => 48,
        "sha512" => 64,
        _ => return false,
    };
    base64::engine::general_purpose::STANDARD
        .decode(digest)
        .is_ok_and(|bytes| bytes.len() == length)
}

/// `wss://host[:port]` for an `https://` URL, `ws://…` for `http://`; none
/// for anything else, or a host with characters a policy can't carry.
fn socket_origin(public_url: &str) -> Option<String> {
    let (scheme, rest) = public_url.split_once("://")?;
    let socket = match scheme {
        "https" => "wss",
        "http" => "ws",
        _ => return None,
    };
    let authority = rest.split(['/', '?', '#']).next()?;
    let plain = !authority.is_empty()
        && authority
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b));
    plain.then(|| format!("{socket}://{authority}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_policy_allows_the_apps_own_scripts_and_nothing_inline() {
        let policy = policy("https://una.example/", &[]).unwrap();
        let policy = policy.to_str().unwrap();
        for directive in [
            "default-src 'self'",
            "script-src 'self';",
            "style-src 'self'",
            "img-src 'self' data: blob: https:",
            "connect-src 'self' wss://una.example;",
            "object-src 'none'",
            "base-uri 'self'",
            "frame-ancestors 'none'",
        ] {
            assert!(policy.contains(directive), "{directive} in {policy}");
        }
        assert!(!policy.contains("unsafe"), "{policy}");
        assert!(!policy.contains("nonce"), "{policy}");
    }

    #[test]
    fn inline_scripts_are_allowed_by_their_hashes() {
        let hash = "sha256-47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=".to_owned();
        let policy = policy("http://localhost:8080", std::slice::from_ref(&hash)).unwrap();
        assert!(
            policy
                .to_str()
                .unwrap()
                .contains(&format!("script-src 'self' '{hash}';")),
            "{policy:?}"
        );
        assert!(policy.to_str().unwrap().contains("ws://localhost:8080"));
    }

    #[test]
    fn what_isnt_a_hash_never_reaches_the_policy() {
        for bad in [
            "'unsafe-inline'",
            "sha256-",
            "sha256-abc",
            "md5-47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=",
            "sha256-47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=; script-src *",
        ] {
            assert!(policy("http://x", &[bad.to_owned()]).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_socket_origin_comes_from_the_public_url() {
        assert_eq!(
            socket_origin("https://a.example").as_deref(),
            Some("wss://a.example")
        );
        assert_eq!(
            socket_origin("http://127.0.0.1:8080/x?y").as_deref(),
            Some("ws://127.0.0.1:8080")
        );
        assert_eq!(socket_origin("ftp://a.example"), None);
        assert_eq!(socket_origin("https://a.example;evil"), None);
        assert_eq!(socket_origin("https://user@a.example"), None);
    }
}
