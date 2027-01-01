//! A workspace's name and its `slug`, the name its address is made of: one
//! label of a host name, unique on the server.

use sqlx::PgConnection;
use una_core::{Error, FieldError, Id, Result};
use una_kernel::AppState;

const MAX_SLUG: usize = 40;

/// Labels a site uses for itself or may come to, and those a browser or a
/// mail server gives a meaning.
const RESERVED: &[&str] = &[
    "about",
    "abuse",
    "account",
    "accounts",
    "admin",
    "administrator",
    "agents",
    "api",
    "app",
    "apps",
    "assets",
    "auth",
    "autoconfig",
    "autodiscover",
    "beta",
    "billing",
    "blog",
    "cdn",
    "chat",
    "client",
    "community",
    "contact",
    "dashboard",
    "demo",
    "dev",
    "developer",
    "developers",
    "docs",
    "download",
    "email",
    "files",
    "forum",
    "ftp",
    "git",
    "help",
    "home",
    "hostmaster",
    "id",
    "images",
    "imap",
    "info",
    "internal",
    "join",
    "legal",
    "local",
    "localhost",
    "login",
    "logout",
    "mail",
    "mcp",
    "media",
    "mta-sts",
    "mx",
    "new",
    "news",
    "ns1",
    "ns2",
    "oauth",
    "official",
    "ops",
    "pay",
    "payments",
    "pop",
    "postmaster",
    "preview",
    "pricing",
    "privacy",
    "register",
    "root",
    "sales",
    "sandbox",
    "secure",
    "security",
    "signin",
    "signup",
    "smtp",
    "sso",
    "staff",
    "staging",
    "static",
    "status",
    "store",
    "studio",
    "support",
    "system",
    "team",
    "terms",
    "test",
    "threads",
    "una",
    "upload",
    "uploads",
    "webmaster",
    "workspace",
    "workspaces",
    "ws",
    "www",
];

pub(crate) fn check_name(name: &str) -> std::result::Result<String, FieldError> {
    let name = name.trim();
    if (1..=100).contains(&name.chars().count()) && !name.chars().any(char::is_control) {
        Ok(name.to_owned())
    } else {
        Err(FieldError::new(
            "name",
            "invalid_length",
            "Use 1 to 100 characters.",
        ))
    }
}

/// A slug as it is kept, or why it can't be one. Two hyphens in a row are
/// refused: a label that has them third may be another alphabet's, which
/// reads as another name.
pub(crate) fn check_slug(slug: &str) -> std::result::Result<String, FieldError> {
    let slug = slug.trim().to_ascii_lowercase();
    let fits = (2..=MAX_SLUG).contains(&slug.len())
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !slug.starts_with('-')
        && !slug.ends_with('-')
        && !slug.contains("--");
    if !fits {
        return Err(FieldError::new(
            "slug",
            "invalid_format",
            "Use 2 to 40 lowercase letters, digits and single hyphens between them.",
        ));
    }
    if RESERVED.contains(&slug.as_str()) {
        return Err(FieldError::new("slug", "reserved", "Choose another one."));
    }
    Ok(slug)
}

/// What a name's slug would be: its Latin letters and digits, hyphens for
/// what is between them. `None` when that leaves nothing to call it by.
fn slug_of(name: &str) -> Option<String> {
    let mut slug = String::new();
    for c in name.to_lowercase().chars() {
        if slug.len() >= MAX_SLUG - 7 {
            break;
        }
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    check_slug(slug.trim_matches('-')).ok()
}

fn random() -> Result<String> {
    const LETTERS: &[u8] = b"abcdefghijkmnpqrstuvwxyz23456789";
    let mut bytes = [0_u8; 6];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("system RNG failed: {e}"))?;
    Ok(bytes
        .iter()
        .map(|b| char::from(LETTERS[usize::from(*b) % LETTERS.len()]))
        .collect())
}

/// Makes a workspace, in the caller's transaction. Without a `slug` it gets
/// one from its name, with something after it when that is taken.
pub(crate) async fn make(
    conn: &mut PgConnection,
    state: &AppState,
    name: &str,
    slug: Option<&str>,
) -> Result<(Id, String)> {
    let id = state.new_id()?;
    if let Some(slug) = slug {
        return if insert(conn, id, name, slug).await? {
            Ok((id, slug.to_owned()))
        } else {
            Err(Error::conflict("slug_taken"))
        };
    }
    let base = slug_of(name);
    let mut next = match &base {
        Some(base) => base.clone(),
        None => format!("w-{}", random()?),
    };
    for _ in 0..5 {
        if insert(conn, id, name, &next).await? {
            return Ok((id, next));
        }
        next = format!("{}-{}", base.as_deref().unwrap_or("w"), random()?);
    }
    Err(Error::conflict("slug_taken"))
}

async fn insert(conn: &mut PgConnection, id: Id, name: &str, slug: &str) -> Result<bool> {
    let made = sqlx::query!(
        "INSERT INTO workspaces (id, name, slug) VALUES ($1, $2, $3) ON CONFLICT (slug) DO NOTHING",
        id.get(),
        name,
        slug,
    )
    .execute(conn)
    .await?;
    Ok(made.rows_affected() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slug_is_one_label_of_a_host_name() {
        for good in ["acme", "a1", "acme-2", "3d-print", " Acme "] {
            assert!(check_slug(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "a",
            "-acme",
            "acme-",
            "ac me",
            "acme.io",
            "xn--80ak6aa92e",
            "a--b",
            "кафе",
            "www",
            "API",
        ] {
            assert!(check_slug(bad).is_err(), "{bad}");
        }
        assert!(check_slug(&"a".repeat(40)).is_ok());
        assert!(check_slug(&"a".repeat(41)).is_err());
    }

    #[test]
    fn a_name_gives_its_slug() {
        assert_eq!(slug_of("Acme, Inc.").as_deref(), Some("acme-inc"));
        assert_eq!(
            slug_of("  Ana's   studio ").as_deref(),
            Some("ana-s-studio")
        );
        assert_eq!(slug_of("Кафе"), None);
        assert_eq!(slug_of("Admin"), None);
        let long = slug_of(&"very long name ".repeat(6)).unwrap();
        assert!(long.len() <= MAX_SLUG - 7, "{long}");
    }
}
