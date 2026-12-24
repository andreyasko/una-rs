//! Kinds of notification: what each carries, which of UNA's groups it is
//! in, and the channels it may go out on with the site's starting choice
//! for each. Admins override the starting choices and may switch a channel
//! off for everyone; a profile overrides them for itself (`una-notify`).

use std::ops::Deref;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::AppState;
use crate::payload::PayloadSpec;

/// What a notification is about, as UNA groups its settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum NotificationGroup {
    /// Activity related to the recipient: their items, their requests.
    Personal,
    /// Activity by profiles, or in items, the recipient follows.
    Following,
    /// Activity in spaces (groups, events) the recipient follows.
    Context,
    /// Anything else.
    Other,
}

impl NotificationGroup {
    pub const ALL: [Self; 4] = [Self::Personal, Self::Following, Self::Context, Self::Other];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Personal => "personal",
            Self::Following => "following",
            Self::Context => "context",
            Self::Other => "other",
        }
    }
}

/// Where a notification goes out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    /// The notifications list and its unread count.
    InApp,
    Email,
    Push,
}

impl Channel {
    pub const ALL: [Self; 3] = [Self::InApp, Self::Email, Self::Push];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::InApp => "in_app",
            Self::Email => "email",
            Self::Push => "push",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == name)
    }

    /// The channel's bit in `notifications.channels`.
    pub fn bit(self) -> i16 {
        match self {
            Self::InApp => 1,
            Self::Email => 2,
            Self::Push => 4,
        }
    }

    fn index(self) -> usize {
        match self {
            Self::InApp => 0,
            Self::Email => 1,
            Self::Push => 2,
        }
    }
}

/// The catalog keys a kind's email and push are worded with, besides its
/// label (`<module>.notification.<name>.label`). Their arguments are
/// `{actor}`, `{others}`, `{count}`, `{title}`, `{site}` and `{link}`.
pub const CHANNEL_STRINGS: [(Channel, &[&str]); 2] = [
    (Channel::Email, &["email.subject", "email.body"]),
    (Channel::Push, &["push.title", "push.body"]),
];

/// One kind of notification, declared with `Registrar::notification`.
///
/// ```ignore
/// r.notification(
///     NotificationSpec::new::<NoData>("graph.followed", "Someone followed the recipient.")
///         .group(NotificationGroup::Personal)
///         .email(true)
///         .push(true),
/// );
/// ```
///
/// A kind starts in the `personal` group, in the app and on by default,
/// and without email or push. Each channel it offers is on or off for
/// everyone until an admin or the profile says otherwise.
#[derive(Debug, Clone)]
pub struct NotificationSpec {
    pub payload: PayloadSpec,
    pub group: NotificationGroup,
    /// Per channel: `None` when the kind doesn't go out on it, else
    /// whether it does by default.
    defaults: [Option<bool>; 3],
    /// The field of `data` naming the profile (a group) the notification
    /// is about, for one about no content.
    about: Option<&'static str>,
    /// Whether this site sends the kind; `None` when every site does.
    sent_where: Option<fn(&AppState) -> bool>,
}

impl NotificationSpec {
    /// A kind whose `data` is written as JSON and checked against `T`.
    pub fn new<T: ToSchema + DeserializeOwned>(
        kind: &'static str,
        description: &'static str,
    ) -> Self {
        Self {
            payload: PayloadSpec::new::<T>(kind, description),
            group: NotificationGroup::Personal,
            defaults: [Some(true), None, None],
            about: None,
            sent_where: None,
        }
    }

    /// For a kind that only some sites send, by their configuration: where
    /// `sent` says no, it isn't among the settings of members or of the
    /// site. It stays declared, so the API's document is the same for all.
    pub fn only_where(mut self, sent: fn(&AppState) -> bool) -> Self {
        self.sent_where = Some(sent);
        self
    }

    /// See [`NotificationSpec::only_where`].
    pub fn sent_here(&self, state: &AppState) -> bool {
        self.sent_where.is_none_or(|sent| sent(state))
    }

    /// Says which field of `data` holds the profile (a group, say) the
    /// notification is about, when it's about no content: emails link to
    /// that profile's page and call it `{title}`. Without it, and without
    /// content, they link to the actor's.
    pub fn about_profile(mut self, field: &'static str) -> Self {
        self.about = Some(field);
        self
    }

    /// See [`NotificationSpec::about_profile`].
    pub fn profile_field(&self) -> Option<&'static str> {
        self.about
    }

    pub fn group(mut self, group: NotificationGroup) -> Self {
        self.group = group;
        self
    }

    /// Offers the in-app channel, on or off by default.
    pub fn in_app(self, on: bool) -> Self {
        self.channel(Channel::InApp, Some(on))
    }

    /// Offers email, on or off by default. The kind's catalog then needs
    /// `email.subject` and `email.body`.
    pub fn email(self, on: bool) -> Self {
        self.channel(Channel::Email, Some(on))
    }

    /// Offers push, on or off by default. The kind's catalog then needs
    /// `push.title` and `push.body`.
    pub fn push(self, on: bool) -> Self {
        self.channel(Channel::Push, Some(on))
    }

    /// Sets whether the kind goes out on `channel` (`None`: never) and if
    /// so whether it does by default.
    pub fn channel(mut self, channel: Channel, default: Option<bool>) -> Self {
        self.defaults[channel.index()] = default;
        self
    }

    /// Whether the kind goes out on `channel` by default, or `None` when it
    /// never does.
    pub fn default_for(&self, channel: Channel) -> Option<bool> {
        self.defaults[channel.index()]
    }

    /// The channels the kind may go out on, in order.
    pub fn channels(&self) -> impl Iterator<Item = Channel> + '_ {
        Channel::ALL
            .into_iter()
            .filter(|c| self.default_for(*c).is_some())
    }

    /// The module's own part of the kind: `followed` of `graph.followed`.
    pub fn name(&self) -> &'static str {
        self.payload
            .kind
            .split_once('.')
            .map_or(self.payload.kind, |(_, name)| name)
    }

    /// The catalog key of the kind's `part` (`label`, `email.subject` ...).
    pub fn string_key(&self, part: &str) -> String {
        let module = self.payload.kind.split_once('.').map_or("", |(m, _)| m);
        format!("{module}.notification.{}.{part}", self.name())
    }

    /// Every catalog key the kind needs in English: its label and the
    /// wording of each channel it offers besides the app.
    pub fn required_strings(&self) -> Vec<String> {
        let mut keys = vec![self.string_key("label")];
        for (channel, parts) in CHANNEL_STRINGS {
            if self.default_for(channel).is_some() {
                keys.extend(parts.iter().map(|p| self.string_key(p)));
            }
        }
        keys
    }
}

impl Deref for NotificationSpec {
    type Target = PayloadSpec;

    fn deref(&self) -> &PayloadSpec {
        &self.payload
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NoData;

    #[test]
    fn a_kind_offers_the_app_until_told_more() {
        let spec = NotificationSpec::new::<NoData>("graph.followed", "x");
        assert_eq!(spec.channels().collect::<Vec<_>>(), [Channel::InApp]);
        assert_eq!(
            spec.required_strings(),
            ["graph.notification.followed.label"]
        );
        let spec = spec
            .email(false)
            .push(true)
            .group(NotificationGroup::Context);
        assert_eq!(spec.default_for(Channel::Email), Some(false));
        assert_eq!(spec.default_for(Channel::Push), Some(true));
        assert_eq!(spec.group, NotificationGroup::Context);
        assert_eq!(
            spec.required_strings(),
            [
                "graph.notification.followed.label",
                "graph.notification.followed.email.subject",
                "graph.notification.followed.email.body",
                "graph.notification.followed.push.title",
                "graph.notification.followed.push.body",
            ]
        );
    }
}
