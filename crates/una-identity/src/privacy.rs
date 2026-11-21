//! Who a viewer is to a profile, and what the profile's audiences let them
//! do: see it (`visible_to`) and start a conversation with it
//! (`contactable_by`), as UNA's `allow_view_to` and `allow_contact_to`.
//!
//! Everything that asks reads the same ties (blocks, friendship, follow)
//! with the one query here: a profile's fields, its page, its connections,
//! its timeline and conversations. A profile open to the public costs no
//! query, and neither does a guest or the owner: their answer follows from
//! the audience alone.
//!
//! Staff are bound by a profile's audience and blocks like anyone (A5):
//! only an elevation of the sensitive `identity.profiles.view_restricted`
//! open on the session lets them past, and each read it lets through is
//! audited (`elevation.read`, [`record_staff_read`]). Starting a
//! conversation is another rule ([`Looker::signed_in`]).

use std::collections::HashMap;

use sqlx::PgExecutor;
use una_acl::Acl;
use una_core::{Error, Id, Result};
use una_kernel::AppState;

use crate::fields::FieldAudience;
use crate::permissions;
use crate::service::Profile;
use crate::viewer::{MaybeViewer, Viewer};

/// What joins an acting profile and another one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Ties {
    /// Either blocks the other.
    pub blocked: bool,
    pub friends: bool,
    /// The acting profile follows the other.
    pub follows: bool,
}

impl Ties {
    /// Where they put a signed-in viewer who is neither the owner nor staff.
    pub fn relation(self) -> Relation {
        if self.blocked {
            Relation::Blocked
        } else if self.friends {
            Relation::Friend
        } else if self.follows {
            Relation::Follower
        } else {
            Relation::Member
        }
    }
}

/// The ties between `acting` and each of `profiles`, in one query however
/// many there are. Every one of `profiles` is answered for.
pub async fn ties<'e>(
    db: impl PgExecutor<'e>,
    acting: Id,
    profiles: &[Id],
) -> Result<HashMap<Id, Ties>> {
    let ids: Vec<i64> = profiles.iter().map(|id| id.get()).collect();
    let rows = sqlx::query!(
        r#"SELECT p.id AS "id!: Id",
                  EXISTS (SELECT 1 FROM blocks
                          WHERE (blocker_id = $1 AND blocked_id = p.id) OR (blocker_id = p.id AND blocked_id = $1))
                  AS "blocked!",
                  EXISTS (SELECT 1 FROM friendships WHERE a_id = LEAST($1, p.id) AND b_id = GREATEST($1, p.id))
                  AS "friends!",
                  EXISTS (SELECT 1 FROM follows WHERE follower_id = $1 AND followee_id = p.id)
                  AS "follows!"
           FROM UNNEST($2::int8[]) AS p(id)"#,
        acting.get(),
        &ids,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            (
                row.id,
                Ties {
                    blocked: row.blocked,
                    friends: row.friends,
                    follows: row.follows,
                },
            )
        })
        .collect())
}

/// How the viewer stands to a profile, worked out once a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relation {
    Guest,
    /// Signed in, neither following nor a friend.
    Member,
    Follower,
    Friend,
    /// Either blocks the other: reached by no audience.
    Blocked,
    /// The account the profile belongs to.
    Owner,
    /// Staff the audience doesn't bind; which staff is the caller's rule
    /// (see [`Looker::staff`]).
    Staff,
}

impl Relation {
    /// Whether what is shown to `audience` reaches the viewer. What is for
    /// members never reaches a guest, nor what is for followers or friends;
    /// friends see what followers do.
    pub fn sees(self, audience: FieldAudience) -> bool {
        use FieldAudience as A;
        match self {
            Self::Owner | Self::Staff => true,
            Self::Blocked => false,
            Self::Guest => audience == A::Public,
            Self::Member => matches!(audience, A::Public | A::Members),
            Self::Follower => matches!(audience, A::Public | A::Members | A::Followers),
            Self::Friend => audience != A::Private,
        }
    }
}

/// Who is looking, as [`relation`] needs it.
#[derive(Debug, Clone, Copy)]
pub struct Looker {
    /// The signed-in account; `None` for a guest.
    pub account: Option<Id>,
    /// The profile it acts as.
    pub acting: Option<Id>,
    /// Whether the viewer passes every audience: for reading a profile,
    /// an open elevation of `identity.profiles.view_restricted`
    /// ([`Looker::of`]); for starting a conversation, whoever may edit any
    /// profile ([`Looker::signed_in`]); for its fields' values, the fields
    /// module's own permission.
    pub staff: bool,
}

impl Looker {
    /// The viewer as profile privacy sees them for reading a profile:
    /// staff are those with an elevation of the sensitive
    /// `identity.profiles.view_restricted` open on this session (one query,
    /// from the primary, for its holders alone). UNA let its moderators
    /// past `allow_view_to` by their role; here the role is a reason to
    /// ask, and each read past an audience is audited.
    pub async fn of(state: &AppState, viewer: &MaybeViewer) -> Result<Self> {
        let Some(viewer) = &viewer.0 else {
            return Ok(Self {
                account: None,
                acting: None,
                staff: false,
            });
        };
        let staff = state
            .ext::<Acl>()
            .allows(&viewer.roles, permissions::PROFILES_VIEW_RESTRICTED)
            && una_acl::elevation::open_for(
                state.db(),
                viewer.session_id,
                permissions::PROFILES_VIEW_RESTRICTED,
            )
            .await?
            .is_some();
        Ok(Self {
            account: Some(viewer.account_id),
            acting: viewer.profile_id,
            staff,
        })
    }

    /// The same viewer with no way past an audience: what their own ties
    /// show them.
    pub fn as_themselves(self) -> Self {
        Self {
            staff: false,
            ..self
        }
    }

    /// The viewer as starting a conversation sees them: staff are those
    /// who may edit any profile, whom every `contactable_by` takes a
    /// message from, as UNA's moderators.
    pub fn signed_in(state: &AppState, viewer: &Viewer) -> Self {
        Self {
            account: Some(viewer.account_id),
            acting: viewer.profile_id,
            staff: state
                .ext::<Acl>()
                .allows(&viewer.roles, permissions::PROFILES_EDIT_ANY),
        }
    }

    /// The viewer's relation to a profile `owner` owns, from ties that were
    /// read already (`None`: there are none to read, as for a guest).
    pub fn relation_from(&self, owner: Id, ties: Option<Ties>) -> Relation {
        self.settled(owner)
            .unwrap_or_else(|| ties.unwrap_or_default().relation())
    }

    /// What the viewer is without asking the database, when that settles
    /// it: a guest, the owner, staff, or someone signed in who acts as no
    /// profile and so has no ties.
    fn settled(&self, owner: Id) -> Option<Relation> {
        let Some(account) = self.account else {
            return Some(Relation::Guest);
        };
        if account == owner {
            Some(Relation::Owner)
        } else if self.staff {
            Some(Relation::Staff)
        } else if self.acting.is_none() {
            Some(Relation::Member)
        } else {
            None
        }
    }
}

/// The viewer's relation to `profile`, which the account `owner` owns: one
/// query when they act as a profile other than the owner's and aren't
/// staff, none otherwise.
pub async fn relation<'e>(
    db: impl PgExecutor<'e>,
    looker: Looker,
    profile: Id,
    owner: Id,
) -> Result<Relation> {
    if let Some(settled) = looker.settled(owner) {
        return Ok(settled);
    }
    let Some(acting) = looker.acting else {
        return Ok(Relation::Member);
    };
    let found = ties(db, acting, &[profile]).await?;
    Ok(found.get(&profile).copied().unwrap_or_default().relation())
}

/// Whether the viewer may see `profile` beyond its name and picture, by
/// its `visible_to`. No query for a public profile, a guest, the owner or
/// staff; one for anyone else. A block doesn't hide a public profile, as
/// before there were audiences.
pub async fn may_view(state: &AppState, viewer: &MaybeViewer, profile: &Profile) -> Result<bool> {
    if profile.visible_to == FieldAudience::Public {
        return Ok(true);
    }
    let looker = Looker::of(state, viewer).await?;
    may_view_as(state, viewer, looker, profile).await
}

/// [`may_view`] for a viewer whose [`Looker::of`] was read already, so
/// staff's elevation is looked up once a request.
pub async fn may_view_as(
    state: &AppState,
    viewer: &MaybeViewer,
    looker: Looker,
    profile: &Profile,
) -> Result<bool> {
    if profile.visible_to == FieldAudience::Public {
        return Ok(true);
    }
    let relation = relation(
        state.db().ro(),
        looker.as_themselves(),
        profile.id,
        profile.account_id,
    )
    .await?;
    if relation.sees(profile.visible_to) {
        return Ok(true);
    }
    if looker.staff {
        record_staff_read(state, viewer, profile.id, "profile").await?;
        return Ok(true);
    }
    Ok(false)
}

/// Records a read of `profile` that only the viewer's open elevation of
/// `identity.profiles.view_restricted` let through (`elevation.read`, with
/// its reason, about the profile's account), before it is served: a read
/// whose record fails isn't served. `what` names what was read.
pub async fn record_staff_read(
    state: &AppState,
    viewer: &MaybeViewer,
    profile: Id,
    what: &str,
) -> Result<()> {
    let Some(viewer) = &viewer.0 else {
        return Err(Error::forbidden("profile_restricted"));
    };
    let Some(elevation) = una_acl::elevation::open_for(
        state.db(),
        viewer.session_id,
        permissions::PROFILES_VIEW_RESTRICTED,
    )
    .await?
    else {
        return Err(Error::forbidden("profile_restricted"));
    };
    let mut conn = state.db().rw().acquire().await?;
    una_acl::elevation::record_read(
        &mut conn,
        state.ids(),
        una_acl::Reader {
            account: viewer.account_id,
            profile: viewer.profile_id,
            session: viewer.session_id,
        },
        &elevation,
        profile.to_string(),
        una_acl::Subject::profile(profile),
        serde_json::json!({ "read": what }),
    )
    .await
}

/// [`may_view`], or `403 profile_restricted`.
pub async fn require_view(state: &AppState, viewer: &MaybeViewer, profile: &Profile) -> Result<()> {
    if may_view(state, viewer, profile).await? {
        Ok(())
    } else {
        Err(Error::forbidden("profile_restricted"))
    }
}

/// A profile someone wants to start a conversation with: who owns it and
/// who it takes messages from.
#[derive(Debug, Clone, Copy)]
pub struct Contact {
    pub profile: Id,
    pub account: Id,
    pub contactable_by: FieldAudience,
}

/// Whether every one of `others` takes messages from the viewer, by its
/// `contactable_by`: the viewer's own profiles and staff always do, and
/// seeing the profile isn't needed. One query for all of those that aren't
/// open to the public, none when they all are. Blocks are the caller's to
/// refuse, with their own problem; here a block only fails an audience
/// that isn't public.
pub async fn may_contact<'e>(
    db: impl PgExecutor<'e>,
    looker: Looker,
    others: &[Contact],
) -> Result<bool> {
    let mut ask = Vec::new();
    for other in others {
        if other.contactable_by == FieldAudience::Public {
            continue;
        }
        match looker.settled(other.account) {
            Some(relation) if relation.sees(other.contactable_by) => {}
            Some(_) => return Ok(false),
            None => ask.push(other),
        }
    }
    let Some(acting) = looker.acting.filter(|_| !ask.is_empty()) else {
        return Ok(ask.is_empty());
    };
    let ids: Vec<Id> = ask.iter().map(|other| other.profile).collect();
    let found = ties(db, acting, &ids).await?;
    Ok(ask.iter().all(|other| {
        found
            .get(&other.profile)
            .copied()
            .unwrap_or_default()
            .relation()
            .sees(other.contactable_by)
    }))
}

/// [`may_contact`], or `403 contact_restricted`.
pub async fn require_contact<'e>(
    db: impl PgExecutor<'e>,
    looker: Looker,
    others: &[Contact],
) -> Result<()> {
    if may_contact(db, looker, others).await? {
        Ok(())
    } else {
        Err(Error::forbidden("contact_restricted"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every audience against every relation: a guest sees only what is
    /// public, never what is for members; a block hides everything.
    #[test]
    fn who_sees_which_audience() {
        use FieldAudience as A;
        use Relation as R;
        let all = [A::Public, A::Members, A::Followers, A::Friends, A::Private];
        let seen =
            |relation: R| -> Vec<A> { all.into_iter().filter(|a| relation.sees(*a)).collect() };
        assert_eq!(seen(R::Guest), [A::Public]);
        assert_eq!(seen(R::Member), [A::Public, A::Members]);
        assert_eq!(seen(R::Follower), [A::Public, A::Members, A::Followers]);
        assert_eq!(
            seen(R::Friend),
            [A::Public, A::Members, A::Followers, A::Friends]
        );
        assert_eq!(seen(R::Blocked), []);
        assert_eq!(seen(R::Owner), all);
        assert_eq!(seen(R::Staff), all);
    }

    /// A block outranks friendship and a follow; friendship a follow.
    #[test]
    fn ties_make_one_relation() {
        let ties = |blocked, friends, follows| Ties {
            blocked,
            friends,
            follows,
        };
        assert_eq!(ties(false, false, false).relation(), Relation::Member);
        assert_eq!(ties(false, false, true).relation(), Relation::Follower);
        assert_eq!(ties(false, true, true).relation(), Relation::Friend);
        assert_eq!(ties(true, true, true).relation(), Relation::Blocked);
    }

    /// Who is settled without the database, and who needs their ties read.
    #[test]
    fn guests_owners_and_staff_need_no_ties() {
        let owner = Id::from_raw(7);
        let looker = |account: Option<i64>, acting: Option<i64>, staff| Looker {
            account: account.map(Id::from_raw),
            acting: acting.map(Id::from_raw),
            staff,
        };
        assert_eq!(
            looker(None, None, false).settled(owner),
            Some(Relation::Guest)
        );
        assert_eq!(
            looker(Some(7), Some(1), true).settled(owner),
            Some(Relation::Owner)
        );
        assert_eq!(
            looker(Some(8), Some(2), true).settled(owner),
            Some(Relation::Staff)
        );
        assert_eq!(
            looker(Some(8), None, false).settled(owner),
            Some(Relation::Member)
        );
        assert_eq!(looker(Some(8), Some(2), false).settled(owner), None);
    }
}
