-- Reads every profile, and holds up no write while it does.
ALTER TABLE profiles VALIDATE CONSTRAINT profiles_workspace_id_fkey;
