//! Two of the feature switches that other settings hold: they were
//! published to clients and enforced nothing. Turning one on is refused,
//! saying where the setting is, so that nobody takes it for done; a site
//! that had one on is told in the log as it starts (`docs/upgrade.md`).

use serde_json::Value;
use una_core::{FieldError, Result};
use una_kernel::{AppState, SettingsGroup};

use crate::{FeatureSwitches, SettingsChecks};

/// The switch, and what to do instead.
const MOVED: [(&str, &str); 2] = [
    (
        "invite_only_signup",
        "Sign-up by invitation is `invite_only` in the `invites` settings.",
    ),
    (
        "member_agents_enabled",
        "Who chats with agents is the permission `agents.chat` of each role; the agents module turned off takes them away from everyone.",
    ),
];

/// Those `value` turns on.
fn turned_on(value: &Value) -> impl Iterator<Item = (&'static str, &'static str)> {
    MOVED
        .into_iter()
        .filter(|(key, _)| value.get(key) == Some(&Value::Bool(true)))
}

fn check(value: &Value) -> Result<()> {
    let errors: Vec<FieldError> = turned_on(value)
        .map(|(key, instead)| FieldError::new(key, "moved", instead))
        .collect();
    if errors.is_empty() {
        Ok(())
    } else {
        Err(una_core::Error::Invalid(errors))
    }
}

/// Takes them out of a snapshot being restored: they enforced nothing, so
/// what was in force is restored without them.
pub(crate) fn forget(group: &str, value: &mut Value) {
    if let (FeatureSwitches::KEY, Some(fields)) = (group, value.as_object_mut()) {
        for (key, _) in MOVED {
            fields.remove(key);
        }
    }
}

pub(crate) async fn install(state: &AppState) -> anyhow::Result<()> {
    state.ext::<SettingsChecks>().install(
        FeatureSwitches::KEY,
        std::sync::Arc::new(|_state, value| Box::pin(async move { check(&value) })),
    );
    let stored = sqlx::query_scalar!(
        "SELECT value FROM settings WHERE key = $1",
        FeatureSwitches::KEY
    )
    .fetch_optional(state.db().rw())
    .await?;
    for (key, instead) in stored.iter().flat_map(turned_on) {
        tracing::warn!(
            switch = key,
            "a feature switch that did nothing was on and is ignored. {instead}"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_moved_switch_is_refused_on_and_ignored_off() {
        let Err(una_core::Error::Invalid(errors)) =
            check(&json!({ "invite_only_signup": true, "member_agents_enabled": true }))
        else {
            panic!("refused");
        };
        assert_eq!(errors.len(), 2);
        assert!(check(&json!({ "invite_only_signup": false, "comments_enabled": false })).is_ok());
        let mut old = json!({ "invite_only_signup": true, "comments_enabled": false });
        forget("feature_switches", &mut old);
        assert_eq!(old, json!({ "comments_enabled": false }));
    }
}
