-- Servers keep each role's permission overrides and each Studio role's
-- permissions in memory; any change to them tells every server to reload,
-- whichever path made it (the API, the CLI, the importer or SQL by hand).
CREATE FUNCTION acl_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('una_changes', 'ext:acl');
    RETURN NULL;
END $$;

CREATE TRIGGER role_permissions_changed AFTER INSERT OR UPDATE OR DELETE OR TRUNCATE ON role_permissions
    FOR EACH STATEMENT EXECUTE FUNCTION acl_changed();
CREATE TRIGGER studio_role_permissions_changed AFTER INSERT OR UPDATE OR DELETE OR TRUNCATE ON studio_role_permissions
    FOR EACH STATEMENT EXECUTE FUNCTION acl_changed();
