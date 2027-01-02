/**
 * A site's profile fields in NEO: what a form sends for one (an entry of the
 * body's `fields`, as its hint's `entry` says) and how a profile's information
 * words its values. Kept apart from the components so node can test it.
 */
import type { Schema } from 'una-rs-client';
import { wallToIso } from './zoned-time.ts';

type InfoField = Schema<'InfoField'>;
type FieldEntry = Schema<'FieldEntry'>;

/**
 * What the form state keeps a property under. react-hook-form reads `.` and `[` in a name as a
 * path, so a site-defined field's property (`fields.birthday`, `fields.organization.motto`) has
 * its dots turned into `:`, which no property's name holds (they are snake_case words joined
 * by dots), so no two properties share a key.
 */
export function stateKey(name: string): string {
    return name.split('.').join(':');
}

/** Where the audience chosen for a field is kept, beside its value: `@` is in no key either. */
export function audienceStateKey(name: string): string {
    return `${stateKey(name)}@audience`;
}

/** One end of a range's schema. */
type Bound = { minimum?: number; maximum?: number; [other: string]: unknown };

/**
 * A range field's bounds, from its schema (`{ min: { minimum, maximum }, max: … }`, from the
 * field's rules), or `null` when its rules set none: there is then no span to draw.
 */
export function rangeBounds(prop: { properties?: Record<string, Bound> }): [number, number] | null {
    const end = prop.properties?.min ?? prop.properties?.max;
    const [min, max] = [end?.minimum, end?.maximum];
    return typeof min === 'number' && typeof max === 'number' && min <= max ? [min, max] : null;
}

/**
 * A field's value as its entry sends it: tagged with the field's type (`value_type`),
 * from what its widget holds; `null` when empty, which clears it.
 */
export function entryValue(widget: string, type: string, value: unknown): Record<string, unknown> | null {
    const empty = value === undefined || value === null || value === '';
    switch (widget) {
        case 'toggle':
            return { type, value: !!Number(value) };
        case 'multi_select':
        case 'checkboxes':
            return Array.isArray(value) && value.length ? { type, values: value.map(String) } : null;
        case 'range': {
            // NEO's double range keeps "min-max"; an unset one holds ''.
            const match = /^(-?[\d.]+)-(-?[\d.]+)$/.exec(String(value ?? ''));
            const [min, max] = match ? [Number(match[1]), Number(match[2])] : [NaN, NaN];
            return Number.isFinite(min) && Number.isFinite(max) ? { type, min, max } : null;
        }
        case 'number':
            return empty || Number.isNaN(Number(value)) ? null : { type, value: Number(value) };
        case 'date_time': {
            const at = empty ? undefined : wallToIso(String(value));
            return at ? { type, value: at } : null;
        }
        case 'rich_text':
            return empty ? null : { type, value_html: String(value) };
        default:
            return empty ? null : { type, value: String(value) };
    }
}

/** What a form knows of one field when it is sent. */
export type EntryChange = {
    /** The field's name, as the entry names it. */
    name: string;
    widget: string;
    valueType: string;
    value: unknown;
    /** What it started as. */
    before: unknown;
    /** The audience chosen, when the field has a chooser, and what it started as. */
    audience?: unknown;
    audienceBefore?: unknown;
    /** An edit sends a cleared value; a new item leaves an empty one out. */
    editing: boolean;
    /** A new item sends a required field's value even when it wasn't changed (a toggle left off). */
    required?: boolean;
};

/**
 * The entry a form sends for a field: its value when it changed, its audience when that
 * changed (alone, the value stays as it is), or nothing when neither did. A new item also
 * sends a required field's value as it stands, since una-rs keeps nothing for it to fall
 * back on.
 */
export function entryInput(change: EntryChange): Record<string, unknown> | null {
    const value = entryValue(change.widget, change.valueType, change.value);
    const changed =
        JSON.stringify(value) !== JSON.stringify(entryValue(change.widget, change.valueType, change.before)) ||
        (!change.editing && !!change.required && value !== null);
    const audienceChanged = change.audience !== undefined && change.audience !== change.audienceBefore;
    if (!changed && !audienceChanged) return null;
    if (!change.editing && value === null) return null;
    const input: Record<string, unknown> = { field: change.name };
    if (changed) input.value = value;
    if (audienceChanged) input.audience = change.audience;
    return input;
}

/** A field of a form as a problem's path is matched against it. */
export type ProblemField = {
    /** Its form-state key. */
    key: string;
    /** Its schema property. */
    name: string;
    /** For a site-defined field, the entry it is sent as. */
    entry?: Pick<FieldEntry, 'list' | 'name'> | null;
    /** Shown and sent now (a new profile's fields apply to the kind chosen). */
    applies: boolean;
};

/**
 * The field a write's problem goes on, by its path: a site-defined field's are under its entry
 * (`fields.motto`, `fields.motto.audience`) whatever its property, and go on the one that applies
 * now, as a person's and an organization's field of one name both have that path; the form's own
 * under the path's first part. `undefined` when no shown field has it (an entry of a kind not
 * chosen, `fields[0].field`): the form shows it as its own problem.
 */
export function problemTarget(path: string, fields: ProblemField[]): string | undefined {
    const entries = fields.filter((f) => f.entry && (path === `${f.entry.list}.${f.entry.name}` || path.startsWith(`${f.entry.list}.${f.entry.name}.`)));
    if (entries.length) return entries.find((f) => f.applies)?.key;
    const first = path.split(/[.[]/)[0] ?? '';
    // Forms have no picker for friends: what is wrong with everyone picked is said at the roles.
    const own = first === 'selected_profiles' ? 'selected_roles' : first;
    return fields.find((f) => !f.entry && f.applies && f.name === own)?.key;
}

/** A `YYYY-MM-DD` day in the viewer's language, without moving it across time zones. */
export function formatDay(day: string, locale: string): string {
    const [y, m, d] = day.split('-').map(Number);
    if (!y || !m || !d) return day;
    try {
        return new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeZone: 'UTC' }).format(new Date(Date.UTC(y, m - 1, d)));
    } catch {
        return day;
    }
}

function formatNumber(n: number, locale: string): string {
    try {
        return new Intl.NumberFormat(locale).format(n);
    } catch {
        return String(n);
    }
}

/**
 * A value of a profile's information as text in the viewer's language: choices worded by
 * the catalog (`choice_keys`), dates and numbers by the locale. `null` for rich text, which
 * is drawn as HTML.
 */
export function valueText(field: InfoField, messages: Record<string, string>, locale: string, yesNo: [string, string]): string | null {
    const value = field.value;
    const chosen = (values: string[]) => values.map((v, i) => {
        const key = field.choice_keys?.[i];
        return (key && messages[key]) || v;
    });
    switch (value.type) {
        case 'text':
        case 'textarea':
            return value.value;
        case 'rich_text':
            return null;
        case 'number':
            return formatNumber(value.value, locale);
        case 'date':
            return formatDay(value.value, locale);
        case 'datetime': {
            const at = new Date(value.value);
            if (Number.isNaN(at.getTime())) return value.value;
            try {
                return new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeStyle: 'short' }).format(at);
            } catch {
                return at.toISOString();
            }
        }
        case 'boolean':
            return value.value ? yesNo[0] : yesNo[1];
        case 'select':
        case 'radio':
            return chosen([value.value])[0] ?? value.value;
        case 'multi_select':
        case 'checkboxes':
            return chosen(value.values).join(', ');
        case 'range':
            return `${formatNumber(value.min, locale)} – ${formatNumber(value.max, locale)}`;
    }
}
