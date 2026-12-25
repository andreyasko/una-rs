//! A message from the form to the email it becomes: stored only so that the
//! mail job can word it, and gone again.

use std::collections::BTreeMap;
use std::time::Duration;

use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use una_core::{Error, Id, Result};
use una_kernel::jobs::in_batches;
use una_kernel::{AppState, Job};
use una_mail::{ComposeWith, Composed, Composer, ReplyTo, SendEmail};

use crate::ContactSettings;

/// A message whose fields have passed their rules.
#[derive(Debug, Clone)]
pub struct CheckedMessage {
    pub(crate) name: String,
    pub(crate) email: String,
    pub(crate) subject: String,
    pub(crate) body: String,
}

/// Who wrote a message.
pub(crate) enum Writer {
    Account(Id),
    /// With what tells their message sent again from another, when their
    /// client gave a key for that.
    Guest(Option<Vec<u8>>),
}

impl Writer {
    fn parts(&self) -> (Option<i64>, Option<&[u8]>) {
        match self {
            Self::Account(account) => (Some(account.get()), None),
            Self::Guest(repeat) => (None, repeat.as_deref()),
        }
    }
}

/// Who gets the messages.
pub(crate) enum Recipient {
    /// The address in the settings.
    Address(String),
    /// The site's first administrator, mailed at the address that account
    /// has confirmed when the email goes out.
    Admin(una_acl::FirstAdmin),
}

impl Recipient {
    /// Whom a message sent now goes to; 403 `contact_closed` when there is
    /// nobody, so that nobody's message is taken and then lost.
    pub(crate) async fn find(state: &AppState) -> Result<Self> {
        let set = state.settings().get::<ContactSettings>();
        let email = set.email.trim();
        if !email.is_empty() {
            return Ok(Self::Address(email.to_owned()));
        }
        una_acl::first_admin(state.db())
            .await?
            .map(Self::Admin)
            .ok_or(Error::forbidden("contact_closed"))
    }

    fn email(self, state: &AppState) -> SendEmail {
        match self {
            Self::Address(to) => SendEmail {
                to,
                locale: state.site_locale(),
                ..SendEmail::default()
            },
            Self::Admin(admin) => SendEmail {
                account: Some(admin.account),
                locale: admin.locale,
                ..SendEmail::default()
            },
        }
    }
}

/// Whether this is a guest's message that was taken before, sent again
/// because its answer was lost.
pub(crate) async fn sent_already(state: &AppState, from: &Writer) -> Result<bool> {
    let (_, Some(repeat)) = from.parts() else {
        return Ok(false);
    };
    let known = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM contact_messages WHERE repeat_key = $1) AS "known!""#,
        repeat,
    )
    .fetch_one(state.db().rw())
    .await?;
    Ok(known)
}

/// Stores the message and queues its email, both or neither; neither when
/// the same message arrived twice at once and this is the second.
pub(crate) async fn send(
    state: &AppState,
    from: Writer,
    message: &CheckedMessage,
    to: Recipient,
) -> Result<()> {
    let id = state.new_id()?;
    let (account, repeat) = from.parts();
    let mut tx = state.db().rw().begin().await?;
    let stored = sqlx::query!(
        "INSERT INTO contact_messages (id, account_id, repeat_key, name, email, subject, body)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         ON CONFLICT (repeat_key) WHERE repeat_key IS NOT NULL DO NOTHING",
        id.get(),
        account,
        repeat,
        message.name,
        message.email,
        message.subject,
        message.body,
    )
    .execute(&mut *tx)
    .await?;
    if stored.rows_affected() == 0 {
        return Ok(());
    }
    let email = SendEmail {
        compose: Some(ComposeWith {
            by: Compose::NAME.into(),
            data: json!({ "id": id }),
        }),
        ..to.email(state)
    };
    email.queue(&mut tx, state.ids()).await?;
    tx.commit().await?;
    Ok(())
}

/// Words a message's email from its row when the mail job sends it.
pub(crate) struct Compose;

impl Compose {
    const NAME: &'static str = "contact";
}

/// Which message an email is of.
#[derive(Deserialize)]
struct Of {
    id: Id,
}

impl Composer for Compose {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn compose<'a>(
        &'a self,
        state: &'a AppState,
        data: &'a Value,
        _locale: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<Option<Composed>>> {
        Box::pin(async move {
            let Of { id } = Of::deserialize(data)?;
            let row = sqlx::query!(
                "SELECT name, email, subject, body FROM contact_messages WHERE id = $1",
                id.get(),
            )
            .fetch_optional(state.db().rw())
            .await?;
            let Some(row) = row else {
                return Ok(None);
            };
            let answer = state.settings().get::<ContactSettings>().reply_to;
            let reply_to = answer.then(|| ReplyTo {
                name: row.name.clone(),
                email: row.email.clone(),
            });
            Ok(Some(Composed {
                template: "contact.email.message".into(),
                args: BTreeMap::from([
                    ("name".into(), row.name),
                    ("email".into(), row.email),
                    ("subject".into(), row.subject),
                    ("message".into(), row.body),
                ]),
                reply_to,
                ..Composed::default()
            }))
        })
    }
}

/// Rows deleted per statement.
const BATCH: i64 = 1_000;

/// Deletes what a deleted account wrote, sent yet or not.
pub(crate) async fn forget_account(state: &AppState, account: Id) -> anyhow::Result<()> {
    in_batches(BATCH as u64, Duration::MAX, || async {
        let done = sqlx::query!(
            "DELETE FROM contact_messages WHERE id IN (
                 SELECT id FROM contact_messages WHERE account_id = $1 LIMIT $2)",
            account.get(),
            BATCH,
        )
        .execute(state.db().rw())
        .await?;
        Ok(done.rows_affected())
    })
    .await?;
    Ok(())
}

/// Deletes messages older than 30 days: their emails went out long ago, or
/// never will.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct PruneMessages;

impl Job for PruneMessages {
    const KIND: &'static str = "contact.prune_messages";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        in_batches(BATCH as u64, Duration::from_mins(1), || async {
            let done = sqlx::query!(
                "DELETE FROM contact_messages WHERE id IN (
                     SELECT id FROM contact_messages
                     WHERE created_at < now() - interval '30 days' LIMIT $1)",
                BATCH,
            )
            .execute(state.db().rw())
            .await?;
            Ok(done.rows_affected())
        })
        .await?;
        Ok(())
    }
}
