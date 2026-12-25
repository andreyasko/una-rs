/**
 * What a form from una-rs (`/forms/{name}`) holds and sends, apart from the
 * components that draw it so node can test it: its fields from the body's JSON
 * Schema and hints, what each starts at in the form state, and the body a
 * submit sends.
 */
import type { Schema } from 'una-rs-client';
import type { Accept } from 'app/components/una-rs/media';
import { audienceStateKey, entryInput, stateKey } from './fields.ts';

export type FormDoc = Schema<'Form'>;
type Widget = Schema<'Widget'>;
type Hint = Schema<'FieldHint'>;

export type Prop = {
    type?: string | string[];
    enum?: string[];
    format?: string;
    $ref?: string;
    oneOf?: Prop[];
    anyOf?: Prop[];
    maxLength?: number;
    minimum?: number;
    maximum?: number;
    properties?: Record<string, Prop>;
    default?: unknown;
};

export type FieldDesc = {
    /** The schema property: `display_name`, or `fields.birthday` for a field the site defines. */
    name: string;
    /** What the form state keeps it under (`stateKey`): react-hook-form would read the dots as a path. */
    key: string;
    /** Its hint, for a field that comes with one. */
    hint?: Hint;
    widget: Widget | 'unsupported';
    prop: Prop;
    nullable: boolean;
    required: boolean;
    options?: string | null;
    /** For media fields: what may be uploaded. */
    accept?: Accept;
    /** A link on the field's label line ("Forgot password?"). */
    link?: Schema<'FieldLink'> | null;
};

/** A property's schema with `$ref`s followed and `null` alternatives folded into `nullable`. */
export function resolveProp(schema: any, start: Prop): { prop: Prop; nullable: boolean } {
    let prop = start ?? {};
    // A default sits next to a `$ref`, not in the referenced type.
    const fallback = prop.default;
    let nullable = false;
    for (let depth = 0; depth < 5; depth++) {
        if (prop.$ref) {
            prop = schema.$defs?.[prop.$ref.split('/').pop() ?? ''] ?? {};
            continue;
        }
        const alternatives = prop.oneOf ?? prop.anyOf;
        if (alternatives) {
            const real = alternatives.filter((p) => p.type !== 'null');
            nullable ||= real.length < alternatives.length;
            prop = real[0] ?? {};
            continue;
        }
        break;
    }
    if (Array.isArray(prop.type)) {
        nullable ||= prop.type.includes('null');
        prop = { ...prop, type: prop.type.find((t) => t !== 'null') };
    }
    if (prop.default === undefined && fallback !== undefined) prop = { ...prop, default: fallback };
    return { prop, nullable };
}

function inferWidget(prop: Prop): FieldDesc['widget'] {
    if (prop.enum) return 'select';
    if (prop.type === 'boolean') return 'toggle';
    if (prop.type === 'integer' || prop.type === 'number') return 'number';
    if (prop.format === 'date-time') return 'date_time';
    if (prop.type === 'string') return 'text';
    return 'unsupported';
}

/** The form's fields in display order: hinted ones first, then the rest of the schema. */
export function describe(form: FormDoc): FieldDesc[] {
    const schema = form.schema as any;
    const properties: Record<string, Prop> = schema.properties ?? {};
    const required = new Set<string>(schema.required ?? []);
    const hinted = form.fields.map((h) => h.field);
    const names = [...hinted, ...Object.keys(properties).filter((n) => !hinted.includes(n))];
    return names
        .filter((name) => properties[name])
        .map((name) => {
            const hint = form.fields.find((h) => h.field === name);
            const { prop, nullable } = resolveProp(schema, properties[name]!);
            return {
                name,
                key: stateKey(name),
                hint,
                widget: hint?.widget ?? inferWidget(prop),
                prop,
                nullable,
                required: required.has(name) || !!hint?.required,
                options: hint?.options,
                accept: hint?.accept as Accept | undefined,
                link: hint?.link ?? null,
            };
        });
}

/** Fields drawn here. */
export const SHOWN: ReadonlySet<FieldDesc['widget']> = new Set([
    'text', 'textarea', 'rich_text', 'email', 'password', 'number', 'toggle', 'date_time', 'date', 'select', 'radio',
    'multi_select', 'checkboxes', 'range', 'context', 'media', 'poll',
]);

/** The viewer's time zone as the tz database names it (`Europe/Berlin`), or nothing. */
function localZone(): string | undefined {
    try {
        return Intl.DateTimeFormat().resolvedOptions().timeZone || undefined;
    } catch {
        return undefined;
    }
}

export type PollValue = { question: string; options: string[]; hidden_results: number | boolean };

/** The empty editor value; a poll that stays empty isn't sent. */
export const EMPTY_POLL: PollValue = { question: '', options: ['', ''], hidden_results: 0 };

/** The poll as una-rs takes it, or `undefined` for none. */
export function pollBody(value: unknown): unknown {
    const poll = value as PollValue | undefined;
    if (!poll) return undefined;
    const options = (poll.options ?? []).map((o) => String(o ?? '').trim()).filter(Boolean);
    const question = String(poll.question ?? '').trim();
    if (!question && !options.length) return undefined;
    return { question, options, hidden_results: !!Number(poll.hidden_results) };
}

/** An ISO time as the "YYYY-MM-DD HH:MM" NEO's date picker keeps, in local time. */
function toPickerTime(iso: unknown): string {
    if (typeof iso !== 'string' || !iso) return '';
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return '';
    const pad = (n: number) => String(n).padStart(2, '0');
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** A field's value as NEO's field component takes it. */
function toFieldValue(field: FieldDesc, value: unknown): unknown {
    if (field.widget === 'poll') return EMPTY_POLL;
    if (field.widget === 'toggle') return value ? 1 : 0;
    if (field.widget === 'multi_select' || field.widget === 'checkboxes') return Array.isArray(value) ? value.map(String) : [];
    if (field.widget === 'range') {
        // NEO's double range keeps "min-max"; an unset one holds '' until a span is set.
        const range = value as { min?: unknown; max?: unknown } | null | undefined;
        return typeof range?.min === 'number' && typeof range?.max === 'number' ? `${range.min}-${range.max}` : '';
    }
    if (field.widget === 'media' && field.prop.type === 'array') return Array.isArray(value) ? value.map(String) : [];
    if (field.widget === 'date_time') return toPickerTime(value);
    if (value === null || value === undefined) return '';
    return typeof value === 'number' ? String(value) : value;
}

/** A field's value as una-rs takes it; `undefined` leaves it out. */
function toBodyValue(field: FieldDesc, value: unknown): unknown {
    if (field.widget === 'poll') return pollBody(value);
    if (field.widget === 'toggle') return !!Number(value);
    if (field.widget === 'media' && field.prop.type === 'array') return Array.isArray(value) ? value : [];
    const empty = value === undefined || value === null || value === '';
    if (empty) return field.nullable ? null : field.required ? '' : undefined;
    if (field.widget === 'number') return Number(value);
    if (field.widget === 'date_time') {
        const d = new Date(String(value).replace(' ', 'T'));
        return Number.isNaN(d.getTime()) ? undefined : d.toISOString();
    }
    return value;
}

/** Where a field's audience is kept in the form state, beside its value. */
export function audienceKey(field: FieldDesc): string {
    return audienceStateKey(field.name);
}

/** Whether a choice may be none, as an optional radio set's "None" button. */
export function mayBeEmpty(field: FieldDesc): boolean {
    const optional = field.nullable || (!field.required && field.prop.default === undefined);
    return optional && (field.widget === 'select' || field.widget === 'context' || field.widget === 'radio');
}

/** What the form state starts from: the edited item's `values`, or a new item's `preset` and the schema's defaults. */
export function startValues(fields: FieldDesc[], values: FormDoc['values'], preset: Record<string, unknown> = {}): Record<string, unknown> {
    return Object.fromEntries(
        fields.flatMap((f) => {
            const given = values ? values[f.name] : (preset[f.name] ?? f.prop.default);
            // A new event starts in the viewer's own time zone.
            let value = f.name === 'timezone' && !given && !values ? localZone() : given;
            // A required choice with nothing chosen starts on its first, as its list shows it
            // (a new profile's kind), so the fields shown for it are there from the start.
            if (value == null && f.widget === 'select' && f.required && !f.nullable) value = f.prop.enum?.[0] ?? f.hint?.choices?.[0]?.value;
            const entries: [string, unknown][] = [[f.key, toFieldValue(f, value)]];
            // Who sees it: as chosen before, or the field's default.
            if (f.hint?.audience) entries.push([audienceKey(f), values?.[`${f.name}.audience`] ?? f.hint.audience.default]);
            return entries;
        }),
    );
}

/**
 * The body a submit sends, from the form state (`data`) and what it started as (`initial`).
 * `hidden` fills fields that aren't shown.
 */
export function bodyOf({ fields, applies, hidden = {}, data, initial, editing }: {
    fields: FieldDesc[];
    /** Whether a field is shown now (its hint's `when`). */
    applies: (field: FieldDesc) => boolean;
    hidden?: Record<string, unknown>;
    data: Record<string, unknown>;
    initial: Record<string, unknown>;
    editing: boolean;
}): Record<string, unknown> {
    const body: Record<string, unknown> = {};
    for (const field of fields) {
        if (field.name in hidden) {
            body[field.name] = hidden[field.name];
            continue;
        }
        if (!SHOWN.has(field.widget)) continue;
        const entry = field.hint?.entry;
        if (entry) {
            // A site-defined field: an entry of the body's list (`fields`), sent when its value or
            // its audience changed, and only while it applies.
            if (!applies(field)) continue;
            // A new item's empty field is left out; its required ones una-rs names.
            const input = entryInput({
                name: entry.name,
                widget: field.widget,
                valueType: entry.value_type,
                value: data[field.key],
                before: initial[field.key],
                audience: field.hint?.audience ? data[audienceKey(field)] : undefined,
                audienceBefore: initial[audienceKey(field)],
                editing,
                required: field.required,
            });
            if (!input) continue;
            const list = (body[entry.list] ??= []) as Record<string, unknown>[];
            list.push(input);
            continue;
        }
        const value = toBodyValue(field, data[field.key]);
        if (value === undefined) continue;
        // An edit sends what changed, and a new item what was set: una-rs
        // keeps or defaults the rest.
        const before = editing ? initial[field.key] : toFieldValue(field, field.prop.default);
        const untouched = JSON.stringify(value) === JSON.stringify(toBodyValue(field, before));
        if (untouched && (editing || !field.required)) continue;
        body[field.name] = value;
    }
    return body;
}
