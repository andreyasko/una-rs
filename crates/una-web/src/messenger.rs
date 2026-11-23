//! The messenger's addresses (docs/web-member-messenger.md, "Addresses"):
//! everything under `/messages`, a member's alone. A guest asking for one
//! is sent to sign in and back; NEO's and the emails' older addresses
//! (`/messenger…`) lead to theirs, once, with a `301`. Both only where the
//! app answers `/messages` for members (`[web] member_routes`).

/// The messenger's own path: `/messages` and everything under it.
fn under_messages(path: &str) -> bool {
    path.strip_prefix("/messages")
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// An id as a path's segment or a query's value: digits, at most 19.
fn id(text: &str) -> Option<&str> {
    (!text.is_empty() && text.len() <= 19 && text.bytes().all(|b| b.is_ascii_digit()))
        .then_some(text)
}

/// Where a `/messenger…` address leads now: NEO's sections (`inbox`,
/// `direct`, `favorites`, `saved`) and conversations, and a profile's
/// Message (`?profile_id=`). `None` for every other path.
pub(crate) fn old_address(path: &str, query: Option<&str>) -> Option<String> {
    let rest = path.strip_prefix("/messenger")?;
    if !(rest.is_empty() || rest.starts_with('/')) {
        return None;
    }
    let segments: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
    if segments.is_empty() {
        let profile = query.and_then(|q| {
            form_urlencoded::parse(q.as_bytes())
                .find(|(name, _)| name == "profile_id")
                .and_then(|(_, value)| id(&value).map(str::to_owned))
        });
        return Some(match profile {
            Some(profile) => format!("/messages/new?to={profile}"),
            None => "/messages".to_owned(),
        });
    }
    // A conversation in any section is the conversation.
    if let Some(conversation) = segments.get(1).and_then(|s| id(s)) {
        return Some(format!("/messages/{conversation}"));
    }
    Some(
        match segments[0] {
            "favorites" => "/messages?filter=starred",
            "saved" => "/messages/saved",
            _ => "/messages",
        }
        .to_owned(),
    )
}

/// Where a guest asking for a messenger's address goes: sign in, then back
/// to it. `None` for any other path.
pub(crate) fn sign_in_first(path: &str, query: Option<&str>) -> Option<String> {
    if !under_messages(path) {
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
        for (path, query, to) in [
            ("/messenger", None, "/messages"),
            ("/messenger/", None, "/messages"),
            ("/messenger", Some("profile_id=12"), "/messages/new?to=12"),
            (
                "/messenger",
                Some("x=1&profile_id=12"),
                "/messages/new?to=12",
            ),
            ("/messenger", Some("profile_id=x"), "/messages"),
            ("/messenger/inbox", None, "/messages"),
            ("/messenger/inbox/34", None, "/messages/34"),
            ("/messenger/direct/34", None, "/messages/34"),
            ("/messenger/favorites", None, "/messages?filter=starred"),
            ("/messenger/saved", None, "/messages/saved"),
            ("/messenger/saved/34", None, "/messages/34"),
            ("/messenger/inbox/x", None, "/messages"),
            ("/messenger/elsewhere", None, "/messages"),
        ] {
            assert_eq!(old_address(path, query).as_deref(), Some(to), "{path}");
        }
        for path in ["/messengers", "/messages", "/x/messenger", "/"] {
            assert_eq!(old_address(path, None), None, "{path}");
        }
    }

    #[test]
    fn a_guest_signs_in_and_comes_back() {
        assert_eq!(
            sign_in_first("/messages", None).as_deref(),
            Some("/sign-in?next=%2Fmessages")
        );
        assert_eq!(
            sign_in_first("/messages/12", Some("x=1&y=2")).as_deref(),
            Some("/sign-in?next=%2Fmessages%2F12%3Fx%3D1%26y%3D2")
        );
        assert_eq!(
            sign_in_first("/messages/new", Some("")).as_deref(),
            Some("/sign-in?next=%2Fmessages%2Fnew")
        );
        for path in ["/messagesx", "/messenger", "/", "/posts/1"] {
            assert_eq!(sign_in_first(path, None), None, "{path}");
        }
    }
}
