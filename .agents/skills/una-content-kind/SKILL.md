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

Never copy visibility, attachment, or listing boilerplate from another module. Describe the kind once as a `KindSpec` and call `una_social::kind`:

- Audience & access: `resolve_audience`, `visible`, `require_edit`, `require_delete`.
- Moderation & spam: `check_new`, `check_edit`, and register `una_social::Announced` (or custom `ModerationHooks`) in `Registrar::install`.
- Announcements: call `una_content::announce` (`ItemPublished`) and `una_content::set_shared`.
- Listings & hydration: `list_ids` + `kind::load` (loads authors, attachments, polls, link previews, and viewer marks in fixed queries per page — never N+1).
- Feed cards (`content_docs`): implement `CardSource`, return the table name from `table()`, and add both `AFTER UPDATE` and `AFTER DELETE` statement triggers calling `una_rows_changed('content.cards', 'id')` and `content_docs_rows_changed('id')`.
