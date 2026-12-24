//! What a module sells: a [`Seller`] per kind of item, installed in
//! [`Sellers`].

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use sqlx::PgConnection;
use una_acl::{RoleSet, Term};
use una_core::{Error, Id, Result};
use una_kernel::AppState;

/// Who is buying: the account and the profile it acts as.
#[derive(Debug, Clone)]
pub struct Buyer {
    pub account: Id,
    pub profile: Id,
    pub roles: RoleSet,
}

/// What an item costs a buyer now, and what it is called on the order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub title: String,
    /// In the currency's minor unit.
    pub amount: i64,
    /// ISO 4217, upper case.
    pub currency: String,
    /// What the purchase gives: a term, or the item for good.
    pub term: Term,
    /// It renews each term until cancelled: a subscription.
    pub recurring: bool,
    /// Free days before a subscription's first charge.
    pub trial_days: i32,
    /// What a profile holds one subscription to at a time (the role, for a
    /// role's price).
    pub group: String,
    /// It replaces what the buyer holds of the same kind now, rather than
    /// starting when their paid time ends.
    pub immediate: bool,
    /// A subscription's first charge waits until then: the buyer's paid
    /// time ends at that moment, and the item starts.
    pub starts_at: Option<DateTime<Utc>>,
}

/// A paid order to deliver.
#[derive(Debug, Clone)]
pub struct Sale {
    pub order: Id,
    pub item: Id,
    /// The buyer's account and profile; `None` once deleted.
    pub account: Option<Id>,
    pub profile: Option<Id>,
    pub term: Term,
    /// A subscription's paid period: the item is held until then, set
    /// rather than added, so a renewal told twice gives nothing more.
    /// `None` adds `term`.
    pub until: Option<DateTime<Utc>>,
    /// Copied from the offer: it replaces what the buyer holds now.
    pub immediate: bool,
    /// A subscription's renewal, rather than what was bought at checkout.
    pub renewal: bool,
    /// A subscription's checkout whose first charge waits until then: the
    /// item starts with that charge, a renewal, and nothing is given now.
    pub starts_at: Option<DateTime<Utc>>,
}

/// A kind of item modules sell. Both calls are idempotent per order: the
/// order is locked and marked paid in the transaction `deliver` runs in,
/// so it is called once per order.
pub trait Seller: Send + Sync + 'static {
    /// The kind, prefixed with the module's name: `roles.price`.
    fn kind(&self) -> &'static str;

    /// What `item` costs `buyer`, or why they can't buy it.
    fn offer<'a>(
        &'a self,
        state: &'a AppState,
        item: Id,
        buyer: &'a Buyer,
    ) -> BoxFuture<'a, Result<Offer>>;

    /// Gives the buyer what they paid for, in the transaction that marks
    /// the order paid. An error leaves the order paid and undelivered,
    /// which staff see and settle by hand.
    fn deliver<'a>(
        &'a self,
        state: &'a AppState,
        conn: &'a mut PgConnection,
        sale: &'a Sale,
    ) -> BoxFuture<'a, Result<()>>;

    /// Takes back what a free trial gave, in the caller's transaction:
    /// the buyer cancelled during it, so it ends now (as UNA does). Only
    /// what the trial added goes: a hold that runs past `trial_until` was
    /// given by something else and stays. Sellers without trials keep the
    /// default, which takes nothing.
    fn end_trial<'a>(
        &'a self,
        _state: &'a AppState,
        _conn: &'a mut PgConnection,
        _ended: &'a TrialEnded,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    /// Takes back what an order refunded in full gave, in the caller's
    /// transaction: what is left of it from now, never what was given by
    /// something else. Sellers that give nothing to take back keep the
    /// default; the refund is money only.
    fn take_back<'a>(
        &'a self,
        _state: &'a AppState,
        _conn: &'a mut PgConnection,
        _refunded: &'a Refunded,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}

/// What a refund takes back.
#[derive(Debug, Clone)]
pub struct Refunded {
    pub order: Id,
    pub item: Id,
    pub profile: Option<Id>,
}

/// A subscription's trial its buyer cancelled.
#[derive(Debug, Clone)]
pub struct TrialEnded {
    pub subscription: Id,
    pub item: Id,
    pub profile: Id,
    /// The end of what the trial gave, its grace included.
    pub trial_until: DateTime<Utc>,
}

/// Every installed seller, by kind.
#[derive(Default)]
pub struct Sellers(RwLock<HashMap<&'static str, Arc<dyn Seller>>>);

impl Sellers {
    /// Installs `seller`. A second one for the same kind replaces the
    /// first, as a site's own module may.
    pub fn install(&self, seller: Arc<dyn Seller>) {
        self.0
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(seller.kind(), seller);
    }

    /// The seller of `kind`, or `404 item` for a kind nobody sells.
    pub fn get(&self, kind: &str) -> Result<Arc<dyn Seller>> {
        self.0
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(kind)
            .cloned()
            .ok_or(Error::not_found("item"))
    }
}
