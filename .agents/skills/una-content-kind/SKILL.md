---
name: una-content-kind
description: Choose between zero-DDL Runtime Types / App Packs (una-types) and compiled Rust content kinds (una_social::kind::KindSpec), and wire visibility, cards, and moderation correctly.
---

# Content Kinds vs. Zero-DDL Runtime Types

## 1. Choose the Right Tier

- **Tier 1 — Zero-DDL Runtime Types & App Packs (`crates/una-types`)**: Use when a community needs structured records (job listings, guides, directories, reviews) with indexed filtering, comments, reactions, moderation, and Studio / agent management **without** database migrations or deploys.
  - Draft and publish a `TypeManifest` via `/api/v1/admin/types` (or bundle types + budgeted `DeclaredSignal`s as an App Pack via `/api/v1/admin/packs`).
  - Map filterable/sortable fields to the fixed pre-indexed slots (`text_slot_1..3`, `num_slot_1..2`, `time_slot_1`, `ref_slot_1`); unindexed fields live in validated `data` JSONB.
  - Breaking field removals or kind changes are refused whenever items exist; publish additive versions instead, or disable non-destructively via `PUT /api/v1/admin/types/{key}/disabled`.
- **Tier 3 — Compiled Rust Content Kind (`una_social::kind::KindSpec`)**: Use when a feature needs custom SQL relations, heavy background pipelines, or external integrations.

## 2. Wiring a Compiled Content Kind

In a site, start with `una make kind <module> <kind>` (`una make kind recipes recipe`): it writes the module below with its tests, and prints what adds it to the site. In una-rs itself, whose migrations and budgets are shared, start from `modules/posts`.

Never copy visibility, attachment, or listing boilerplate from another module. Describe the kind once as a `KindSpec` and call `una_social::kind`:

- Audience & access: `resolve_audience`, `visible`, `require_edit`, `require_delete`.
- Moderation & spam: `check_new`, `check_edit`, and register `una_social::Announced` (or custom `ModerationHooks`) in `Registrar::install`.
- Announcements: call `una_content::announce` (`ItemPublished`).
- Edits: first in the transaction `una_content::hold` (the shared row; `404` once deleted), then `save_state` and `save_shared`, which write only what the edit asks for, so a delete or a hide made since the edit read the item stands. Test it with `una_testkit::meanwhile`.
- Listings & hydration: `list_ids` + `kind::load` (loads authors, attachments, polls, link previews and viewer marks once per page, and answers `can_edit` and `can_delete` by the rules the writes check).
- Covers and attachments: `una_media::with_cover`, `check_count`, `change_attachments` and `split_cover`.
- The dashboard tile: `install_authored_tile`. A moderator's edit of someone else's item: `audit_staff_change_in`.
- Declare each registry the kind installs into or reads with `r.requires::<T>()`, such as `una_content::Cards` and `una_social::ModerationRegistry` (the `una-module` skill, section 4).
- There are no per-module "published" events: every kind announces with `ItemPublished`, which carries the kind.

## 3. Feed Cards

Feeds read prebuilt documents: what every viewer sees the same way about an item lives in `content_docs`, built from the kind's `CardSource` and versioned by triggers (`una docs sync-design`, section 1).

- Implement `CardSource`, name the kind's table in `table()`, and add two triggers on that table, after UPDATE and after DELETE each: `una_rows_changed('content.cards', 'id')` and `content_docs_rows_changed('id')`. The guardrails check both for every cacheable source.
- Every other row the card reads needs triggers too, as polls, media and albums' items have; una-rs's `migrations/*_albums_card_changes.sql` shows a card that shows other items.
- Only a kind that can't tell when its card changes says `cacheable() == false`. Every feed page then builds it, and the budgets show what that costs.
