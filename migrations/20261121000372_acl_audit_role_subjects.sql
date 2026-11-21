-- Role changes so far name the account they are about as their target.
-- Row locks on those rows only, before the log becomes append-only
-- (the next file): reads and new rows go on meanwhile.
UPDATE admin_audit SET subject_account_id = target::bigint
WHERE (action LIKE 'role.%' OR action LIKE 'studio_role.%')
  AND subject_account_id IS NULL
  AND target ~ '^[0-9]{1,18}$';
