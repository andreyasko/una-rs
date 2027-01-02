//! What the recipients of notifications may see.

use std::collections::{BTreeMap, HashMap, HashSet};

use una_content::ViewerCtx;
use una_core::{Id, Result};
use una_kernel::AppState;

use crate::Note;

/// What a recipient would be allowed to see. A notification goes by the
/// item's audience, never by what staff may look at: the view
/// permissions (`content.view_unpublished` and the like) aren't asked, whoever
/// holds them. `None` for a profile that isn't there.
pub(crate) async fn recipient_ctx(state: &AppState, profile: Id) -> Result<Option<ViewerCtx>> {
    Ok(recipients(state, &[profile]).await?.pop())
}

/// What each of `profiles` that is there may see as a recipient, in as many
/// queries as for one: by the item's audience, whatever they may look at as
/// staff. For a module that picks whom to tell before it sends notes.
pub async fn recipients(state: &AppState, profiles: &[Id]) -> Result<Vec<ViewerCtx>> {
    let owned = una_identity::owned_beside(state.db(), profiles).await?;
    let mut memberships = state
        .ext::<una_content::Contexts>()
        .memberships_of(state, profiles)
        .await?;
    let roles = una_identity::roles_of_profiles(state, profiles).await?;
    Ok(owned
        .into_iter()
        .map(|(profile, beside)| {
            let memberships = memberships.remove(&profile).unwrap_or_default();
            ViewerCtx {
                workspace: Some(beside.workspace),
                guest: beside.guest,
                signed_in: true,
                acting: Some(profile),
                owned: beside.owned,
                reveal_anonymous: false,
                moderates: memberships
                    .iter()
                    .filter(|m| m.moderates)
                    .map(|m| m.context)
                    .collect(),
                contexts: memberships.into_iter().map(|m| m.context).collect(),
                roles: roles[&profile].iter().map(str::to_owned).collect(),
                // No reader: nothing past the audience, no elevation, no report.
                ..ViewerCtx::default()
            }
        })
        .collect())
}

/// Those of `notes` whose recipient may see what they're about, and those
/// about no item, in the order given: a few queries, and one for each item.
pub(crate) async fn retain_visible<T>(
    state: &AppState,
    notes: Vec<T>,
    note: impl Fn(&T) -> &Note,
) -> Result<Vec<T>> {
    let mut told: BTreeMap<Id, HashSet<Id>> = BTreeMap::new();
    for n in notes.iter().map(&note) {
        if let Some(object) = n.object_id {
            told.entry(object).or_default().insert(n.recipient);
        }
    }
    if told.is_empty() {
        return Ok(notes);
    }
    let recipients: HashSet<Id> = told.values().flatten().copied().collect();
    let recipients: Vec<Id> = recipients.into_iter().collect();
    let contexts: HashMap<Id, ViewerCtx> = self::recipients(state, &recipients)
        .await?
        .into_iter()
        .filter_map(|ctx| Some((ctx.acting?, ctx)))
        .collect();
    let mut seen: HashSet<(Id, Id)> = HashSet::new();
    for (object, recipients) in told {
        let viewers: Vec<&ViewerCtx> = recipients.iter().filter_map(|r| contexts.get(r)).collect();
        let by = una_content::seen_by(state, object, &viewers).await?;
        seen.extend(by.into_iter().map(|recipient| (object, recipient)));
    }
    Ok(notes
        .into_iter()
        .filter(|n| {
            let n = note(n);
            n.object_id
                .is_none_or(|object| seen.contains(&(object, n.recipient)))
        })
        .collect())
}
