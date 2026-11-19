-- A profile field's default audience has no picks.
ALTER TABLE field_defs
    ADD CONSTRAINT field_defs_audience_default_selected_check CHECK (audience_default <> 'selected') NOT VALID;
