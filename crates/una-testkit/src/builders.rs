//! What a test needs to be there before it starts: posts, groups, comments,
//! conversations and the ties between members, each made through its HTTP
//! route, so it passed the checks a client's does.
//!
//! A builder is valid as it starts, so a test names only what matters to it:
//!
//! ```ignore
//! let club = app.group_by(&ana).set("visibility", "closed").create().await;
//! app.join(&bob, &club).await;
//! let post = app.post_by(&ana).title("Tides").in_group(&club).create().await;
//! let first = app.comment_by(&bob, &post).create().await;
//! ```
//!
//! [`TestApp::item_by`] starts one for any other route, a module's own
//! included. Each item costs the one request that makes it, and one for each
//! picture asked for; background work waits for
//! [`run_pending`](una_kernel::Kernel::run_pending) as it does after any
//! request.
//!
//! The quotas of a client hold here too. A member makes 10 groups a day, and
//! in an hour starts 60 conversations, uploads 300 files and changes 300
//! ties: a test that needs more has several members make them, or lets time
//! [`travel`](TestApp::travel).

use std::fmt;
use std::panic::Location;
use std::time::Duration;

use axum::http::StatusCode;
use serde::Serialize;
use serde_json::{Map, Value, json};
use una_core::Clock;

use crate::{Member, Reply, TestApp};

/// A PNG of one pixel, whole: background work decodes it, and an upload it
/// can't decode is lost to whatever it was for.
const PICTURE: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

/// What a builder made. It prints as its id, so it goes into a path or
/// another builder as it is: `format!("/api/v1/posts/{post}")`.
#[derive(Debug, Clone)]
pub struct Made {
    /// The item's id, which comments, reactions and reports name it by.
    pub id: String,
    /// The whole answer. A feed post's is the activity about it, with an id
    /// of its own; a photo's or a file's is the list of those made.
    pub body: Value,
}

impl fmt::Display for Made {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.id)
    }
}

/// What a kind calls the fields that builders name alike, `None` for one it
/// doesn't have. Its route would ignore a field it doesn't know, and make
/// something else than the test reads as making.
#[derive(Debug, Clone, Copy)]
struct Kind {
    title: Option<&'static str>,
    text: Option<&'static str>,
    parent: Option<&'static str>,
    /// Which it has of the fields that every kind calls the same.
    has: &'static [&'static str],
    /// Where its answer has the item's id.
    id: &'static str,
    /// How many pictures it can't be made without, when nothing is attached.
    pictures: usize,
}

const ANY: Kind = Kind {
    title: None,
    text: None,
    parent: None,
    has: &[],
    id: "/id",
    pictures: 0,
};

const GROUP: &str = "context_id";
const CATEGORY: &str = "category_id";
const AUDIENCE: &str = "audience";
const COVER: &str = "cover_media_id";
const MEDIA: &str = "media_ids";
const POLL: &str = "poll";
const PUBLISH_AT: &str = "publish_at";

/// The line of the test a call is on, which a panic in here says: the dev
/// profile has no debug info for a backtrace to say it.
type Line = &'static Location<'static>;

/// Something about to be made, as its author. Nothing is sent before
/// [`create`](Self::create) or [`attempt`](Self::attempt).
#[derive(Clone)]
#[must_use = "nothing is made before `create`"]
pub struct Builder<'a> {
    app: &'a TestApp,
    who: &'a Member,
    route: String,
    kind: Kind,
    fields: Map<String, Value>,
    cover: bool,
    pictures: Option<usize>,
}

impl<'a> Builder<'a> {
    fn new(app: &'a TestApp, who: &'a Member, route: String, kind: Kind) -> Self {
        Self {
            app,
            who,
            route,
            kind,
            fields: Map::new(),
            cover: false,
            pictures: None,
        }
    }

    /// Any field of the request, by its name there. Most routes ignore a
    /// field they don't know, so a misspelt one is as good as left out.
    pub fn set(mut self, field: &str, value: impl Serialize) -> Self {
        let value = serde_json::to_value(value).expect("a field that JSON can hold");
        self.fields.insert(field.to_owned(), value);
        self
    }

    #[track_caller]
    fn known<'n>(&self, name: Option<&'n str>, what: &str) -> &'n str {
        let route = &self.route;
        name.unwrap_or_else(|| panic!("{route} has no {what} a builder knows: use `set`"))
    }

    #[track_caller]
    fn set_known(self, field: &'static str, what: &str, value: impl Serialize) -> Self {
        self.assert_has(field, what);
        self.set(field, value)
    }

    #[track_caller]
    fn assert_has(&self, field: &'static str, what: &str) {
        let has = self.kind.has.contains(&field);
        self.known(has.then_some(field), what);
    }

    /// Its title; a group's or an organization's name.
    #[track_caller]
    pub fn title(self, title: impl Into<String>) -> Self {
        let name = self.known(self.kind.title, "title");
        self.set(name, title.into())
    }

    /// What it says, as the kind takes it: HTML for posts and the like,
    /// plain text for comments and messages.
    #[track_caller]
    pub fn text(self, text: impl Into<String>) -> Self {
        let name = self.known(self.kind.text, "text");
        self.set(name, text.into())
    }

    /// The comment or message it replies to.
    #[track_caller]
    pub fn in_reply_to(self, parent: impl fmt::Display) -> Self {
        let name = self.known(self.kind.parent, "parent");
        self.set(name, parent.to_string())
    }

    #[track_caller]
    pub fn in_group(self, group: impl fmt::Display) -> Self {
        self.set_known(GROUP, "group", group.to_string())
    }

    #[track_caller]
    pub fn in_category(self, category: impl fmt::Display) -> Self {
        self.set_known(CATEGORY, "category", category.to_string())
    }

    /// Who may see it: `public`, `members`, `followers`, `friends`,
    /// `private`.
    #[track_caller]
    pub fn audience(self, audience: &str) -> Self {
        self.set_known(AUDIENCE, "audience", audience)
    }

    /// Shown only to these friends of the author.
    #[track_caller]
    pub fn selected(self, friends: &[&Member]) -> Self {
        let ids: Vec<_> = friends.iter().map(|m| m.profile_id).collect();
        self.audience("selected").set("selected_profiles", ids)
    }

    /// A cover, uploaded when the item is made.
    #[track_caller]
    pub fn with_cover(mut self) -> Self {
        self.assert_has(COVER, "cover");
        self.cover = true;
        self
    }

    /// `n` pictures, uploaded when the item is made.
    #[track_caller]
    pub fn with_pictures(mut self, n: usize) -> Self {
        self.assert_has(MEDIA, "uploads");
        self.pictures = Some(n);
        self
    }

    /// An upload there is already. An upload is used once.
    #[track_caller]
    pub fn attach(mut self, media: impl fmt::Display) -> Self {
        self.assert_has(MEDIA, "uploads");
        self.attached().push(json!(media.to_string()));
        self
    }

    fn attached(&mut self) -> &mut Vec<Value> {
        self.fields
            .entry(MEDIA)
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .expect("`media_ids` is a list")
    }

    /// A poll with two answers.
    #[track_caller]
    pub fn with_poll(self) -> Self {
        let poll = json!({ "question": "Tea or coffee?", "options": ["Tea", "Coffee"] });
        self.set_known(POLL, "poll", poll)
    }

    /// Published `after` this long, by the database's time, which decides
    /// when: [`travel`](TestApp::travel) that far and run what is pending.
    #[track_caller]
    pub fn scheduled(self, after: Duration) -> Self {
        let at = self.app.clock.database_now() + after;
        self.set_known(PUBLISH_AT, "time to be published", at)
            .set("status", "scheduled")
    }

    /// Asks for it and gives whatever was answered, for a test of who is
    /// refused.
    ///
    /// # Panics
    /// When a picture asked for isn't taken.
    #[track_caller]
    pub fn attempt(self) -> impl Future<Output = Reply> {
        self.send(Location::caller())
    }

    async fn send(mut self, line: Line) -> Reply {
        if self.cover {
            let cover = self.app.picture(self.who, line).await;
            self.fields.insert(COVER.into(), json!(cover.id));
        }
        let needed = match self.fields.get(MEDIA) {
            Some(_) => 0,
            None => self.kind.pictures,
        };
        for _ in 0..self.pictures.unwrap_or(needed) {
            let picture = self.app.picture(self.who, line).await;
            self.attached().push(json!(picture.id));
        }
        self.app
            .post(&self.route, &self.who.auth, Value::Object(self.fields))
            .await
    }

    /// Makes it.
    ///
    /// # Panics
    /// When the answer isn't `201 Created` with an id, naming the route, the
    /// test's line, the status and the body.
    #[track_caller]
    pub fn create(self) -> impl Future<Output = Made> {
        self.make(Location::caller())
    }

    async fn make(self, line: Line) -> Made {
        let (route, id) = (self.route.clone(), self.kind.id);
        made(line, &route, id, self.send(line).await)
    }

    /// Makes `n`, one after the other, oldest first. Those with a title have
    /// their number after it: `A post 1`, `A post 2`.
    ///
    /// # Panics
    /// As [`create`](Self::create) does.
    #[track_caller]
    pub fn create_many(self, n: usize) -> impl Future<Output = Vec<Made>> {
        self.make_many(n, Location::caller())
    }

    async fn make_many(self, n: usize, line: Line) -> Vec<Made> {
        let title = self.kind.title.and_then(|name| {
            let title = self.fields.get(name)?.as_str()?;
            Some((name, title.to_owned()))
        });
        let mut all = Vec::with_capacity(n);
        for nth in 1..=n {
            let mut one = self.clone();
            if let Some((name, title)) = &title {
                one = one.set(name, format!("{title} {nth}"));
            }
            all.push(one.make(line).await);
        }
        all
    }
}

/// What a route calls a tie between two members, and how it answers.
type Tie = (&'static str, StatusCode);

const FOLLOW: Tie = ("follow", StatusCode::NO_CONTENT);
const FRIEND: Tie = ("friend", StatusCode::OK);
const BLOCK: Tie = ("block", StatusCode::NO_CONTENT);

fn made(line: Line, route: &str, id: &str, reply: Reply) -> Made {
    expect(line, route, &reply, StatusCode::CREATED);
    let Some(id) = reply.body.pointer(id).and_then(Value::as_str) else {
        panic!("POST {route} ({line}) answered no id: {}", reply.body)
    };
    Made {
        id: id.to_owned(),
        body: reply.body,
    }
}

fn expect(line: Line, route: &str, reply: &Reply, status: StatusCode) {
    let hint = match reply.status {
        StatusCode::TOO_MANY_REQUESTS => " (a member's quota: use several, or `travel`)",
        _ => "",
    };
    assert_eq!(
        reply.status, status,
        "POST {route} ({line}) answered {}, not {status}{hint}: {}",
        reply.status, reply.body
    );
}

/// The kinds of the platform, by who makes them. Each needs its module in
/// the app.
impl TestApp {
    /// Whatever `route` makes, with nothing said of it yet: for a module's
    /// own kind, whose route answers `201` with an `id`. All its fields are
    /// given with [`set`](Builder::set).
    ///
    /// ```ignore
    /// let note = app.item_by(&ana, "/api/v1/notes").set("body", "Hi").create().await;
    /// ```
    pub fn item_by<'a>(&'a self, who: &'a Member, route: &str) -> Builder<'a> {
        Builder::new(self, who, route.to_owned(), ANY)
    }

    fn html_by<'a>(
        &'a self,
        who: &'a Member,
        route: &str,
        has: &'static [&'static str],
    ) -> Builder<'a> {
        let kind = Kind {
            title: Some("title"),
            text: Some("body_html"),
            has,
            ..ANY
        };
        Builder::new(self, who, route.to_owned(), kind)
    }

    pub fn post_by<'a>(&'a self, who: &'a Member) -> Builder<'a> {
        let has = &[GROUP, CATEGORY, AUDIENCE, COVER, MEDIA, POLL, PUBLISH_AT];
        self.html_by(who, "/api/v1/posts", has)
            .title("A post")
            .text("<p>Its text</p>")
    }

    pub fn discussion_by<'a>(&'a self, who: &'a Member) -> Builder<'a> {
        let has = &[GROUP, CATEGORY, AUDIENCE, POLL];
        self.html_by(who, "/api/v1/discussions", has)
            .title("A question")
            .text("<p>Its text</p>")
    }

    /// An event a day ahead.
    pub fn event_by<'a>(&'a self, who: &'a Member) -> Builder<'a> {
        // Ahead of the app's clock and of the database's, which are weeks
        // apart until a test travels.
        let now = self.clock.now().max(self.clock.database_now());
        self.html_by(who, "/api/v1/events", &[GROUP, AUDIENCE, COVER, MEDIA])
            .title("An event")
            .set("starts_at", now + Duration::from_hours(24))
            .set("timezone", "Europe/Berlin")
    }

    pub fn feed_post_by<'a>(&'a self, who: &'a Member) -> Builder<'a> {
        let kind = Kind {
            text: Some("body_html"),
            has: &[GROUP, AUDIENCE, MEDIA, POLL],
            id: "/object/id",
            ..ANY
        };
        Builder::new(self, who, "/api/v1/feed-posts".into(), kind).text("<p>Hello</p>")
    }

    /// An album of nothing, until it is given pictures.
    pub fn album_by<'a>(&'a self, who: &'a Member) -> Builder<'a> {
        let kind = Kind {
            title: Some("title"),
            text: Some("text_html"),
            has: &[GROUP, AUDIENCE, MEDIA],
            ..ANY
        };
        Builder::new(self, who, "/api/v1/albums".into(), kind).title("An album")
    }

    fn uploads_by<'a>(&'a self, who: &'a Member, route: &str) -> Builder<'a> {
        let kind = Kind {
            title: Some("title"),
            text: Some("text_html"),
            has: &[GROUP, AUDIENCE, MEDIA],
            id: "/0/id",
            pictures: 1,
            ..ANY
        };
        Builder::new(self, who, route.to_owned(), kind)
    }

    /// A photo, or one for each upload attached: the id is the first's.
    pub fn photo_by<'a>(&'a self, who: &'a Member) -> Builder<'a> {
        self.uploads_by(who, "/api/v1/photos")
    }

    /// A file, or one for each upload attached: the id is the first's.
    pub fn file_by<'a>(&'a self, who: &'a Member) -> Builder<'a> {
        self.uploads_by(who, "/api/v1/files")
    }

    /// An open group, owned by whoever makes it.
    pub fn group_by<'a>(&'a self, who: &'a Member) -> Builder<'a> {
        let kind = Kind {
            title: Some("display_name"),
            text: Some("about"),
            has: &[COVER],
            ..ANY
        };
        Builder::new(self, who, "/api/v1/groups".into(), kind).title("A group")
    }

    /// A profile of the member's account, which they don't act as yet.
    pub fn organization_by<'a>(&'a self, who: &'a Member) -> Builder<'a> {
        let kind = Kind {
            title: Some("display_name"),
            ..ANY
        };
        Builder::new(self, who, "/api/v1/profiles".into(), kind)
            .set("kind", "organization")
            .title("An organization")
    }

    /// A comment on any item, or a reply with
    /// [`in_reply_to`](Builder::in_reply_to).
    pub fn comment_by<'a>(&'a self, who: &'a Member, on: impl fmt::Display) -> Builder<'a> {
        let kind = Kind {
            text: Some("body"),
            parent: Some("parent_id"),
            ..ANY
        };
        Builder::new(self, who, format!("/api/v1/content/{on}/comments"), kind).text("A comment")
    }

    /// A conversation with one other, or a group's with more; its text is
    /// a first message. The one two members have already is answered `200`,
    /// which [`create`](Builder::create) takes for a mistake.
    pub fn conversation_by<'a>(&'a self, who: &'a Member, with: &[&Member]) -> Builder<'a> {
        let kind = Kind {
            title: Some("title"),
            text: Some("text"),
            has: &[MEDIA],
            ..ANY
        };
        let ids: Vec<_> = with.iter().map(|m| m.profile_id).collect();
        Builder::new(self, who, "/api/v1/conversations".into(), kind).set("member_ids", ids)
    }

    pub fn message_by<'a>(
        &'a self,
        who: &'a Member,
        conversation: impl fmt::Display,
    ) -> Builder<'a> {
        let kind = Kind {
            text: Some("text"),
            parent: Some("reply_to_id"),
            has: &[MEDIA],
            ..ANY
        };
        let route = format!("/api/v1/conversations/{conversation}/messages");
        Builder::new(self, who, route, kind).text("Hello")
    }

    /// A picture `who` uploaded and hasn't used yet. [`upload`](Self::upload)
    /// takes other files.
    ///
    /// # Panics
    /// When the upload is refused.
    #[track_caller]
    pub fn media(&self, who: &Member) -> impl Future<Output = Made> {
        self.picture(who, Location::caller())
    }

    async fn picture(&self, who: &Member, line: Line) -> Made {
        let reply = self.upload(&who.auth, "picture.png", PICTURE).await;
        made(line, "/api/v1/uploads", "/id", reply)
    }

    /// `who` asks to join `group`: `active` when it is open to them,
    /// `pending` when its staff have to approve.
    ///
    /// # Panics
    /// When they are refused.
    #[track_caller]
    pub fn join(&self, who: &Member, group: impl fmt::Display) -> impl Future<Output = String> {
        let line = Location::caller();
        async move {
            let route = format!("/api/v1/groups/{group}/membership");
            let joined = self.done(line, who, &route, StatusCode::OK).await;
            joined["status"].as_str().expect("a status").to_owned()
        }
    }

    async fn tie(&self, line: Line, who: &Member, whom: &Member, (tie, answer): Tie) {
        let route = format!("/api/v1/profiles/{}/{tie}", whom.profile_id);
        self.done(line, who, &route, answer).await;
    }

    /// The answer of a route that takes nothing but its path.
    async fn done(&self, line: Line, who: &Member, route: &str, status: StatusCode) -> Value {
        let reply = self.post(route, &who.auth, json!({})).await;
        expect(line, route, &reply, status);
        reply.body
    }

    /// # Panics
    /// When it is refused, as the other ties below do.
    #[track_caller]
    pub fn follow(&self, who: &Member, whom: &Member) -> impl Future<Output = ()> {
        self.tie(Location::caller(), who, whom, FOLLOW)
    }

    /// Makes the two friends: `one` asks and `other` accepts.
    #[track_caller]
    pub fn befriend(&self, one: &Member, other: &Member) -> impl Future<Output = ()> {
        let line = Location::caller();
        async move {
            self.tie(line, one, other, FRIEND).await;
            self.tie(line, other, one, FRIEND).await;
        }
    }

    #[track_caller]
    pub fn block(&self, who: &Member, whom: &Member) -> impl Future<Output = ()> {
        self.tie(Location::caller(), who, whom, BLOCK)
    }
}
