# `una-types`

Zero-DDL Runtime Type Kernel, Declarative App Packs, and Budgeted Declared Signals for `una-rs`.

## Components

- **Runtime Types (`src/schema.rs`, `src/admin.rs`, `src/items.rs`)**:
  - Immutable, versioned `TypeManifest` definitions (`draft` -> `published` -> `superseded` / `discarded`) backed by an in-memory `ArcSwap` `TypeRegistry` reloaded on `types.changed`.
  - Records live in `type_items` over `content` using fixed pre-indexed slot columns (`text_slot_1..3`, `num_slot_1..2`, `time_slot_1`, `ref_slot_1`) plus schema-validated `data` JSONB — zero runtime `ALTER TABLE` or `CREATE INDEX`.
  - Backward-compatibility checks block removing or changing field kinds while items exist; publishing requires the exact SHA-256 manifest digest and broadcasts `config.changed`.
  - Public CRUD lives at `/api/v1/types`, `/api/v1/types/{key}`, and `/api/v1/types/{key}/items` with `una-social::kind` visibility, comments, reactions, moderation, and `content_docs` card triggers.
- **Declarative App Packs (`src/packs.rs`)**:
  - Bundles one or more `TypeManifest` specs and `DeclaredSignal`s into a SHA-256 digest-bound unit installed atomically in one transaction.
  - Ships built-in starter recipes (`job_board`, `knowledge_base`) at `GET /api/v1/admin/packs/recipes`.
- **Budgeted Declared Signals (`src/signals.rs`)**:
  - Allowlisted reactions (`audit_event`, `log_metric`) on `types.item_created` and `config.changed` with atomic per-UTC-day ceilings (`daily_budget` 1..=10000).
