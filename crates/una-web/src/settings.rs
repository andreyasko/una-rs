//! Settings' addresses (docs/web-member-settings.md, "Addresses and the
//! gate"): everything under `/settings`, and `/confirm`, the page a mailed
//! confirmation links to, a member's alone. A guest asking for one is sent
//! to sign in and back; NEO's older addresses lead to where their jobs
//! went, once, with a `301`. Each only where the app answers the address it
//! leads to for members (`[web] member_routes`), which by default lists
//! every section (stages 4k and 4l) and `/confirm`. Payments' addresses
//! (docs/payments.md, "The pages") are a member's alone too.

/// A member's own paths: `/settings`, `/payments` and everything under
/// them, and `/confirm`.
fn a_members(path: &str) -> bool {
    let under = |root: &str| {
        path.strip_prefix(root)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    under("/settings") || under("/payments") || path == "/confirm" || path == "/confirm/"
}

/// Where NEO's settings pages lead now: the password and the sessions to
/// Sign-in and security, deleting the account to Your data. `None` for
/// every other path.
pub(crate) fn old_address(path: &str) -> Option<&'static str> {
    match path.trim_end_matches('/') {
        "/settings/password" | "/settings/sessions" => Some("/settings/security"),
        "/settings/delete" => Some("/settings/data"),
        _ => None,
    }
}

/// Where a guest asking for one of these addresses goes: sign in, then back to
/// it. `None` for any other path.
pub(crate) fn sign_in_first(path: &str, query: Option<&str>) -> Option<String> {
    if !a_members(path) {
        return None;
    }
    let back = match query.filter(|q| !q.is_empty()) {
        Some(query) => format!("{path}?{query}"),
        None => path.to_owned(),
    };
    let next: String = form_urlencoded::byte_serialize(back.as_bytes()).collect();
    Some(format!("/sign-in?next={next}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_addresses_lead_to_their_new_ones() {
        for (path, to) in [
            ("/settings/password", "/settings/security"),
            ("/settings/password/", "/settings/security"),
            ("/settings/sessions", "/settings/security"),
            ("/settings/delete", "/settings/data"),
        ] {
            assert_eq!(old_address(path), Some(to), "{path}");
        }
        for path in [
            "/settings",
            "/settings/security",
            "/settings/notifications",
            "/settings/passwords",
            "/x/settings/password",
            "/",
        ] {
            assert_eq!(old_address(path), None, "{path}");
        }
    }

    #[test]
    fn a_guest_signs_in_and_comes_back() {
        assert_eq!(
            sign_in_first("/settings", None).as_deref(),
            Some("/sign-in?next=%2Fsettings")
        );
        assert_eq!(
            sign_in_first("/settings/security", Some("")).as_deref(),
            Some("/sign-in?next=%2Fsettings%2Fsecurity")
        );
        assert_eq!(
            sign_in_first("/confirm", Some("token=abc")).as_deref(),
            Some("/sign-in?next=%2Fconfirm%3Ftoken%3Dabc")
        );
        for path in ["/settingsx", "/confirmed", "/confirm/x", "/", "/posts/1"] {
            assert_eq!(sign_in_first(path, None), None, "{path}");
        }
    }
}
