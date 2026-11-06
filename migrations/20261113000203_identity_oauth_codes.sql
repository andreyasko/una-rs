-- OAuth 2 authorization codes are one-time tokens like the others: hashed,
-- single-use, short-lived (`crates/una-identity/src/api/oauth.rs`).

ALTER TYPE token_purpose ADD VALUE IF NOT EXISTS 'oauth_code';
