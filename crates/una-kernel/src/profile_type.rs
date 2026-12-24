//! Types of profile and where their pages are.
//!
//! A profile is a person, an organization, a group, or another type a
//! module adds, as UNA's profile modules are. Each type has pages of its
//! own, named after it: a person's is `/people/{id}`, an organization's
//! `/organizations/{id}`, a group's `/groups/{id}`, and each section of a
//! page is a path under it (`/people/{id}/followers`). The module that
//! owns a type declares it with [`crate::Registrar::profile_type`], and
//! everything that writes a profile's address (the guests' pages, the
//! sitemap, emails, redirects from UNA's addresses and from the old
//! `/profiles/{id}`) asks [`ProfileTypes`], so nothing else lists them.

use std::fmt::Display;

/// A type of profile, as a module declares it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProfileType {
    /// The profiles' `kind`, as the API and `profiles.kind` name it:
    /// `person`.
    pub kind: &'static str,
    /// The first segment of its pages' paths: `people`, so a person's
    /// page is `/people/{id}`.
    pub segment: &'static str,
    /// The sections of its page, each at `/{segment}/{id}/{section}`:
    /// `about`, `followers`. A path of one that the layout has no page
    /// for is answered with the profile's page (`GET /layout/resolve`
    /// names the section).
    pub sections: &'static [&'static str],
    /// Whether members post into it, as into a group: what it holds is then
    /// what was posted there, and not what it wrote itself.
    pub posted_into: bool,
    /// The module that declared it; the registrar sets it.
    pub module: &'static str,
}

impl ProfileType {
    /// A type with no sections, declared by the module registering it.
    pub const fn new(kind: &'static str, segment: &'static str) -> Self {
        Self {
            kind,
            segment,
            sections: &[],
            posted_into: false,
            module: "",
        }
    }

    pub const fn with_sections(mut self, sections: &'static [&'static str]) -> Self {
        self.sections = sections;
        self
    }

    /// A type members post into ([`ProfileType::posted_into`]).
    pub const fn posted_into(mut self) -> Self {
        self.posted_into = true;
        self
    }

    /// The param a list takes for what is this profile's: what was posted
    /// into it, or what it wrote.
    pub fn list_param(&self) -> &'static str {
        if self.posted_into {
            "context"
        } else {
            "author"
        }
    }

    /// The page of profile `id`: `/people/12`.
    pub fn path(&self, id: impl Display) -> String {
        format!("/{}/{id}", self.segment)
    }

    /// The page of one of the tabs profile `id` added: `/people/12/tabs/7`.
    pub fn tab_path(&self, id: impl Display, tab: impl Display) -> String {
        format!("/{}/{id}/{TABS}/{tab}", self.segment)
    }

    /// Whether `section` is one of its page's sections.
    pub fn has_section(&self, section: &str) -> bool {
        self.sections.contains(&section)
    }
}

/// Where a profile's page was before its type was in the path, and still
/// answers: a permanent redirect to the type's.
pub const OLD_SEGMENT: &str = "profiles";

/// The segment before the id of a tab a profile added to its page, whatever
/// its type: `/people/12/tabs/7`. No type has a section of this name.
pub const TABS: &str = "tabs";

/// First segments no type may take: the server's own paths, the app's own
/// pages, and the old address of every profile.
const RESERVED: &[&str] = &[
    OLD_SEGMENT,
    "api",
    "docs",
    "healthz",
    "readyz",
    "assets",
    "sitemaps",
    "og",
    "studio",
    "sign-in",
    "sign-up",
    "auth",
    "settings",
    "notifications",
];

/// What a path names of a profile's pages, read from the path alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProfilePath<'a> {
    /// The type whose segment the path starts with.
    pub ty: &'a ProfileType,
    /// The profile's id, as the path writes it (digits).
    pub id: &'a str,
    /// The section after the id, one of the type's.
    pub section: Option<&'a str>,
    /// The id of the tab the profile added, as the path writes it.
    pub tab: Option<&'a str>,
}

/// Every type of profile modules declared.
#[derive(Debug, Clone, Default)]
pub struct ProfileTypes(Vec<ProfileType>);

impl ProfileTypes {
    pub fn new(types: Vec<ProfileType>) -> Self {
        Self(types)
    }

    pub fn all(&self) -> &[ProfileType] {
        &self.0
    }

    /// The type of profiles of `kind`.
    pub fn of_kind(&self, kind: &str) -> Option<&ProfileType> {
        self.0.iter().find(|t| t.kind == kind)
    }

    /// The type whose pages start with `segment`.
    pub fn at_segment(&self, segment: &str) -> Option<&ProfileType> {
        self.0.iter().find(|t| t.segment == segment)
    }

    /// The page of profile `id` of kind `kind`. A kind no module declared
    /// (a module that was taken out) has its page at the old address.
    pub fn path(&self, kind: &str, id: impl Display) -> String {
        match self.of_kind(kind) {
            Some(ty) => ty.path(id),
            None => format!("/{OLD_SEGMENT}/{id}"),
        }
    }

    /// The page of a section of profile `id`: the page itself when its type
    /// has no such section.
    pub fn section_path(&self, kind: &str, id: impl Display, section: &str) -> String {
        let page = self.path(kind, id);
        match self.of_kind(kind) {
            Some(ty) if ty.has_section(section) => format!("{page}/{section}"),
            _ => page,
        }
    }

    /// What `path` names of a profile's pages: `/people/12` or one of its
    /// sections, `/people/12/followers`, or a tab it added,
    /// `/people/12/tabs/7`. A trailing `/` is allowed.
    pub fn read<'a>(&'a self, path: &'a str) -> Option<ProfilePath<'a>> {
        let path = path.strip_prefix('/')?;
        let path = path.strip_suffix('/').unwrap_or(path);
        let mut parts = path.split('/');
        let ty = self.at_segment(parts.next()?)?;
        let id = parts.next().filter(|id| is_id(id))?;
        let (section, tab) = match parts.next() {
            None => (None, None),
            Some(TABS) => (None, Some(parts.next().filter(|tab| is_id(tab))?)),
            Some(section) if ty.has_section(section) => (Some(section), None),
            Some(_) => return None,
        };
        if parts.next().is_some() {
            return None;
        }
        Some(ProfilePath {
            ty,
            id,
            section,
            tab,
        })
    }

    /// Checks a type a module declares against the ones before it.
    pub(crate) fn check(&self, ty: &ProfileType) -> Result<(), String> {
        let word = |s: &str, extra: char| {
            !s.is_empty()
                && s.len() <= 40
                && s.starts_with(|c: char| c.is_ascii_lowercase())
                && s.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == extra)
        };
        if !word(ty.kind, '_') {
            return Err(format!(
                "profile kind `{}` must be lowercase letters, digits and `_`",
                ty.kind
            ));
        }
        if !word(ty.segment, '-') || RESERVED.contains(&ty.segment) {
            return Err(format!(
                "profile kind `{}` can't have its pages at `/{}`",
                ty.kind, ty.segment
            ));
        }
        for (i, section) in ty.sections.iter().enumerate() {
            let taken = ty.sections[..i].contains(section) || *section == TABS;
            if !word(section, '-') || taken || is_id(section) {
                return Err(format!(
                    "profile kind `{}` has a section `{section}` that isn't one word, or twice",
                    ty.kind
                ));
            }
        }
        if let Some(other) = self.of_kind(ty.kind) {
            return Err(format!(
                "profile kind `{}` is declared by `{}` and `{}`",
                ty.kind, other.module, ty.module
            ));
        }
        if let Some(other) = self.at_segment(ty.segment) {
            return Err(format!(
                "profile kinds `{}` and `{}` both have their pages at `/{}`",
                other.kind, ty.kind, ty.segment
            ));
        }
        Ok(())
    }

    pub(crate) fn push(&mut self, ty: ProfileType) {
        self.0.push(ty);
    }
}

/// Whether a segment is an id: digits, as una-rs's ids are written.
fn is_id(segment: &str) -> bool {
    !segment.is_empty() && segment.len() <= 20 && segment.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECTIONS: &[&str] = &["about", "followers"];

    fn types() -> ProfileTypes {
        let mut types = ProfileTypes::default();
        for ty in [
            ProfileType::new("person", "people").with_sections(SECTIONS),
            ProfileType::new("group", "groups"),
        ] {
            types.check(&ty).unwrap();
            types.push(ty);
        }
        types
    }

    #[test]
    fn a_profiles_page_is_named_by_its_type() {
        let types = types();
        assert_eq!(types.path("person", 12), "/people/12");
        assert_eq!(types.path("group", 3), "/groups/3");
        assert_eq!(types.path("robot", 3), "/profiles/3");
        assert_eq!(
            types.section_path("person", 12, "followers"),
            "/people/12/followers"
        );
        assert_eq!(types.section_path("group", 3, "followers"), "/groups/3");
    }

    #[test]
    fn a_path_is_read_as_a_page_or_its_section() {
        let types = types();
        let read = |path| types.read(path).map(|p| (p.ty.kind, p.id, p.section));
        assert_eq!(read("/people/12"), Some(("person", "12", None)));
        assert_eq!(read("/people/12/"), Some(("person", "12", None)));
        assert_eq!(
            read("/people/12/about"),
            Some(("person", "12", Some("about")))
        );
        for path in [
            "/people",
            "/people/",
            "/people/ana",
            "/people/12/photos",
            "/people/12/about/x",
            "/people/12/tabs",
            "/people/12/tabs/x",
            "/people/12/tabs/7/x",
            "/groups/3/about",
            "/profiles/12",
            "people/12",
            "/people/-1",
        ] {
            assert_eq!(read(path), None, "{path}");
        }
    }

    #[test]
    fn a_tab_a_profile_added_is_read_whatever_its_type() {
        let types = types();
        let read = |path| {
            types
                .read(path)
                .map(|p| (p.ty.kind, p.id, p.section, p.tab))
        };
        assert_eq!(
            read("/people/12/tabs/7"),
            Some(("person", "12", None, Some("7")))
        );
        assert_eq!(
            read("/groups/3/tabs/7/"),
            Some(("group", "3", None, Some("7")))
        );
        let group = types.of_kind("group").unwrap();
        assert_eq!(group.tab_path(3, 7), "/groups/3/tabs/7");
        assert_eq!(group.list_param(), "author");
        assert_eq!(group.posted_into().list_param(), "context");
    }

    #[test]
    fn a_type_is_refused_where_it_would_be_ambiguous() {
        let types = types();
        for bad in [
            ProfileType::new("person", "persons"),
            ProfileType::new("organization", "people"),
            ProfileType::new("organization", "profiles"),
            ProfileType::new("organization", "api"),
            ProfileType::new("Org", "orgs"),
            ProfileType::new("organization", "orgs/x"),
            ProfileType::new("organization", ""),
            ProfileType::new("organization", "orgs").with_sections(&["about", "about"]),
            ProfileType::new("organization", "orgs").with_sections(&["12"]),
            ProfileType::new("organization", "orgs").with_sections(&["tabs"]),
        ] {
            assert!(types.check(&bad).is_err(), "{bad:?}");
        }
        assert!(
            types
                .check(&ProfileType::new("organization", "organizations").with_sections(SECTIONS))
                .is_ok()
        );
    }
}
