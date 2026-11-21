-- A link mailed to an account without a password that confirms the session
-- asking for it, when its provider can't (docs/sign-in-providers.md, O3).
ALTER TYPE token_purpose ADD VALUE IF NOT EXISTS 'email_confirm';
