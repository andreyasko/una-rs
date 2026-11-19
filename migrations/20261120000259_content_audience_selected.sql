-- An item shown to people its author picked: UNA's privacy groups 6
-- ("Specific friends") and 9 ("Specific membership levels"). The value
-- is added on its own, since one transaction can't add an enum value and
-- use it; the next file does.
ALTER TYPE audience ADD VALUE IF NOT EXISTS 'selected';
