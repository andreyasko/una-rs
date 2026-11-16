import { describe, problemOf, type Schema } from './api';

export type FieldForm = Schema<'FieldForm'>;
export type FieldType = Schema<'FieldType'>;
export type FieldDisplay = Schema<'FieldDisplay'>;
export type FieldAudience = Schema<'FieldAudience'>;
export type FieldRules = Schema<'FieldRules'>;
export type AdminField = Schema<'AdminField'>;

/** The kinds of profile with fields, as the Forms app's sections. */
export const FORMS: { id: FieldForm; title: string }[] = [
    { id: 'person', title: 'People' },
    { id: 'organization', title: 'Organizations' },
];

export function isForm(value: string): value is FieldForm {
    return FORMS.some((f) => f.id === value);
}

/** Every type, with UNA's names for them in Studio. */
export const TYPES: { id: FieldType; title: string }[] = [
    { id: 'text', title: 'Text' },
    { id: 'textarea', title: 'Text area' },
    { id: 'rich_text', title: 'Formatted text' },
    { id: 'number', title: 'Number' },
    { id: 'range', title: 'Double range' },
    { id: 'date', title: 'Date' },
    { id: 'datetime', title: 'Date and time' },
    { id: 'boolean', title: 'Switcher' },
    { id: 'select', title: 'Select box' },
    { id: 'radio', title: 'Radio buttons' },
    { id: 'multi_select', title: 'Multiple select box' },
    { id: 'checkboxes', title: 'Checkboxes' },
];

export function typeTitle(type: FieldType): string {
    return TYPES.find((t) => t.id === type)?.title ?? type;
}

export const CHOICE_TYPES: FieldType[] = ['select', 'radio', 'multi_select', 'checkboxes'];
export const UNIQUE_TYPES: FieldType[] = ['text', 'number', 'date', 'select', 'radio'];

export const DISPLAYS: { id: FieldDisplay; title: string; hint: string }[] = [
    { id: 'signup', title: 'Join', hint: 'Signing up, and adding a profile' },
    { id: 'edit', title: 'Edit', hint: 'Editing a profile' },
    { id: 'info', title: 'Info', hint: 'The profile’s information' },
    { id: 'card', title: 'Card', hint: 'The profile’s card in lists' },
];

export const AUDIENCES: { id: FieldAudience; title: string }[] = [
    { id: 'public', title: 'Public' },
    { id: 'members', title: 'Members' },
    { id: 'followers', title: 'Followers' },
    { id: 'friends', title: 'Friends' },
    { id: 'private', title: 'Only the owner' },
];

/** The rule inputs a type takes; the server refuses any other. */
export function rulesFor(type: FieldType): (keyof FieldRules)[] {
    switch (type) {
        case 'text':
            return ['min_length', 'max_length', 'pattern'];
        case 'textarea':
        case 'rich_text':
            return ['min_length', 'max_length'];
        case 'number':
        case 'range':
            return ['min', 'max', 'integer'];
        case 'date':
            return ['min_age', 'max_age'];
        case 'multi_select':
        case 'checkboxes':
            return ['min_choices', 'max_choices'];
        default:
            return [];
    }
}

/** Only the rules `type` takes, so a type change doesn't send ones it can't have. */
export function rulesOf(type: FieldType, rules: FieldRules): FieldRules {
    const keep = rulesFor(type);
    const out: Record<string, unknown> = {};
    for (const key of keep) {
        const value = rules[key];
        if (value !== undefined && value !== null && value !== '') out[key] = value;
    }
    return out as FieldRules;
}

/** Shown when una-rs refuses with a code, in Studio's own words. */
export const PROBLEMS: Record<string, string> = {
    field_name_taken: 'A field of this kind of profile has that name, or had one whose values are still being removed.',
    field_name_in_other_form: 'The other kind of profile has a field of that name, and the two would share its label. Choose another name.',
    field_limit: 'This kind of profile has 100 fields, the most it may have.',
    field_values_dont_fit: 'Some profiles have values that wouldn’t fit. Clear or change them first.',
    standard_field: 'Standard fields can be hidden, not deleted.',
    field_list_taken: 'A list has that key.',
    field_list_limit: 'The site has 200 lists, the most it may have.',
    field_list_in_use: 'A field draws from this list. Change or delete the field first.',
    standard_field_list: 'Standard lists can’t be deleted.',
    field_list_value_taken: 'The list has that value.',
    field_list_value_limit: 'The list has 200 values, the most it may have.',
    field_list_value_in_use: 'Some profiles have chosen this value. Change their choice first.',
};

/** One sentence for a refused change: Studio's words for the codes above. */
export function problemText(error: unknown): string {
    const code = problemOf(error)?.code;
    return (code && PROBLEMS[code]) || describe(error);
}
