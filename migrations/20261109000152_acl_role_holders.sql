-- Studio lists the accounts holding a role.
CREATE INDEX account_roles_role ON account_roles (role, account_id);
