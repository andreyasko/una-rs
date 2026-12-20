/**
 * The rules of a layout form (`layout.form`, `GET /forms/{name}`) drawn by
 * the member app (forms/form.tsx): which fields it shows and how, what
 * each starts at, the body a submit sends, where a refusal's errors go and
 * where the made item lives. Pure, so scripts/test-forms.mjs runs it in
 * Node: type imports only.
 *
 * - A field is its hint's (`fields`, in display order), then the schema's
 *   other properties a widget can be inferred for; `$ref`s are followed
 *   and `null` alternatives make it nullable.
 * - A new item sends what was set, so una-rs's defaults apply to the rest;
 *   an edit (a form with `values`) sends what changed.
 * - Times are typed in local time (`datetime-local`) and sent as ISO.
 */
import type { Schemas } from '../app/api';

export type Form = Schemas['Form'];
export type Hint = Schemas['FieldHint'];

/** A property of the form's JSON Schema, as far as forms read one. */
export type Prop = {
    type?: string | string[];
    enum?: string[];
    format?: string;
    default?: unknown;
    $ref?: string;
    oneOf?: Prop[];
    anyOf?: Prop[];
    items?: Prop;
    minLength?: number;
    maxLength?: number;
    minimum?: number;
    maximum?: number;
};

export type Widget = Hint['widget'];

export type Field = {
    name: string;
    widget: Widget;
    hint: Hint | null;
    prop: Prop;
    nullable: boolean;
    required: boolean;
    /** An array of values: a media field taking several uploads. */
    many: boolean;
};

/** Whether a choice may be left empty: a nullable field, or an optional one with no default (una-rs then picks). One with a default starts on it, so an empty choice would mean nothing. */
export const clearable = (field: Field): boolean => field.nullable || (!field.required && field.prop.default === undefined);

/** Widgets this renderer draws. Others (a password, a range, a hidden field) aren't in the member's forms. */
export const SHOWN: ReadonlySet<string> = new Set(['text', 'textarea', 'rich_text', 'email', 'number', 'toggle', 'date_time', 'date', 'select', 'radio', 'context', 'media', 'poll']);

/** A property with `$ref`s followed and `null` alternatives folded into `nullable`; a default beside a `$ref` kept. */
export function resolveProp(schema: unknown, start: Prop | undefined): { prop: Prop; nullable: boolean } {
    const defs = ((schema as { $defs?: Record<string, Prop> } | null)?.$defs ?? {}) as Record<string, Prop>;
    let prop: Prop = start ?? {};
    const fallback = prop.default;
    let nullable = false;
    for (let depth = 0; depth < 6; depth++) {
        if (prop.$ref) {
            prop = defs[prop.$ref.split('/').pop() ?? ''] ?? {};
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

function inferWidget(prop: Prop): Widget | null {
    if (prop.enum) return 'select';
    if (prop.type === 'boolean') return 'toggle';
    if (prop.type === 'integer' || prop.type === 'number') return 'number';
    if (prop.format === 'date-time') return 'date_time';
    if (prop.type === 'string') return 'text';
    return null;
}

/** The form's fields in display order: its hints first, then the schema's other properties a widget fits. */
export function describe(form: Pick<Form, 'schema' | 'fields'>): Field[] {
    const schema = form.schema as { properties?: Record<string, Prop>; required?: string[] } | null;
    const properties = schema?.properties ?? {};
    const required = new Set(schema?.required ?? []);
    const hinted = form.fields.map((h) => h.field);
    const names = [...hinted, ...Object.keys(properties).filter((n) => !hinted.includes(n))];
    const out: Field[] = [];
    for (const name of names) {
        const hint = form.fields.find((h) => h.field === name) ?? null;
        if (!properties[name] && !hint?.entry) continue;
        const { prop, nullable } = resolveProp(schema, properties[name]);
        const widget = hint?.widget ?? inferWidget(prop);
        if (!widget || !SHOWN.has(widget)) continue;
        out.push({ name, widget, hint, prop, nullable, required: required.has(name) || !!hint?.required, many: prop.type === 'array' });
    }
    return out;
}

/** Fields shown only while another holds a value: a post's time to publish, while it is scheduled. */
const SHOWN_WHILE: Record<string, { field: string; equals: string }> = { publish_at: { field: 'status', equals: 'scheduled' } };

export function applies(field: Field, values: Record<string, unknown>): boolean {
    const when = field.hint?.when ?? SHOWN_WHILE[field.name];
    if (!when) return true;
    return String(values[when.field] ?? '') === when.equals;
}

/** A select's choices from the schema or the hint, by value: words are the caller's (`form.<field>.<value>`). */
export function enumOf(field: Field): string[] {
    if (field.hint?.choices?.length) return field.hint.choices.map((c) => c.value);
    return field.prop.enum ?? [];
}

/** Audiences a new item may be given: `context` (a group's members) only with a group chosen. */
export function audiencesFor(field: Field, inGroup: boolean): string[] {
    return enumOf(field).filter((a) => (a === 'context' ? inGroup : true));
}

/** The viewer's time zone as the tz database names it, or nothing. */
export function localZone(): string {
    try {
        return Intl.DateTimeFormat().resolvedOptions().timeZone || '';
    } catch {
        return '';
    }
}

const pad = (n: number) => String(n).padStart(2, '0');

/** An ISO time as `datetime-local` holds it, in local time. */
export function toLocalInput(iso: unknown): string {
    if (typeof iso !== 'string' || !iso) return '';
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return '';
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export type Poll = { question: string; options: string[]; hidden_results: boolean };

/** What a field holds while it is edited, from an edited item's value, the query's preset or the schema's default. */
export function startValue(field: Field, given: unknown): unknown {
    switch (field.widget) {
        case 'toggle':
            return typeof given === 'boolean' ? given : field.prop.default === true;
        case 'media':
            if (field.many) return Array.isArray(given) ? given.map(String) : [];
            return given == null ? '' : String(given);
        case 'poll':
            return null;
        case 'date_time':
            return toLocalInput(given);
        default:
            if (given == null) return field.prop.default == null ? (field.name === 'timezone' ? localZone() : '') : String(field.prop.default);
            return typeof given === 'number' ? String(given) : String(given);
    }
}

/** The starting values of every field, and of an audience's roles. */
export function startValues(fields: Field[], form: Pick<Form, 'values'>, preset: Record<string, string> = {}): Record<string, unknown> {
    const values: Record<string, unknown> = {};
    for (const f of fields) values[f.name] = startValue(f, form.values ? form.values[f.name] : (preset[f.name] ?? undefined));
    values.selected_roles = Array.isArray(form.values?.selected_roles) ? form.values.selected_roles : [];
    return values;
}

/** A field's value as una-rs takes it; `undefined` leaves it out. */
export function bodyValue(field: Field, value: unknown): unknown {
    switch (field.widget) {
        case 'toggle':
            return !!value;
        case 'media':
            if (field.many) return Array.isArray(value) ? value : [];
            return value ? String(value) : field.nullable ? null : undefined;
        case 'poll': {
            const p = value as Poll | null;
            if (!p) return undefined;
            return { question: p.question.trim(), options: p.options.map((o) => o.trim()).filter(Boolean), hidden_results: p.hidden_results };
        }
    }
    const text = typeof value === 'string' ? value : value == null ? '' : String(value);
    // Text keeps its spaces (a body's are its own); only a choice or a number is trimmed.
    const empty = text.trim() === '';
    if (empty) return field.required ? '' : field.nullable ? null : undefined;
    if (field.widget === 'number') return Number(text.trim());
    if (field.widget === 'date_time') {
        const d = new Date(text);
        return Number.isNaN(d.getTime()) ? text : d.toISOString();
    }
    if (field.widget === 'select' || field.widget === 'context' || field.widget === 'radio') return text.trim();
    return text;
}

/**
 * The body of a submit. A new item sends a required field always (so una-rs says what it lacks) and another only
 * when it differs from where it started; an edit only what changed. Fields not shown (a time to publish while the
 * post isn't scheduled) aren't sent; `selected_roles` goes with the audience `selected`.
 */
export function bodyOf(fields: Field[], values: Record<string, unknown>, start: Record<string, unknown>, editing: boolean): Record<string, unknown> {
    const body: Record<string, unknown> = {};
    for (const f of fields) {
        if (!applies(f, values)) continue;
        const value = bodyValue(f, values[f.name]);
        if (value === undefined) continue;
        const before = bodyValue(f, start[f.name]);
        const same = JSON.stringify(value) === JSON.stringify(before);
        if (same && (editing || !f.required)) continue;
        body[f.name] = value;
    }
    if (values.audience === 'selected' && Array.isArray(values.selected_roles)) body.selected_roles = values.selected_roles;
    return body;
}

/** The field a problem's error belongs to (`poll.options` to `poll`, `selected_roles` to the audience); null when none shown. */
export function targetOf(errorField: string, shown: string[]): string | null {
    if (errorField === 'selected_roles' || errorField === 'selected_profiles') return shown.includes('audience') ? 'audience' : null;
    return shown.find((f) => errorField === f || errorField.startsWith(`${f}.`) || errorField.startsWith(`${f}[`)) ?? null;
}

/** Modules whose items have a page at `/<module>/{id}`. */
const PAGES = new Set(['posts', 'discussions', 'events', 'albums', 'photos', 'videos', 'files', 'groups']);

/**
 * Where the item a form made or edited lives: its page by the form's module, the first one for a form that makes one
 * per upload (photos and files answer a list). `null` when it names none.
 */
export function madePath(formName: string, answer: unknown): string | null {
    const module = formName.split('.')[0] ?? '';
    const item = Array.isArray(answer) ? answer[0] : answer;
    const id = item && typeof item === 'object' ? (item as { id?: unknown }).id : undefined;
    if (!PAGES.has(module) || (typeof id !== 'string' && typeof id !== 'number')) return null;
    return `/${module}/${id}`;
}

/** The API path of the form's action, without the `/api/v1` its document carries. */
export const actionPath = (action: string, prefix = '/api/v1'): string => (action.startsWith(prefix + '/') ? action.slice(prefix.length) : action);

/** What a media field takes, as a file input's `accept`. */
export function acceptOf(field: Field): string | undefined {
    const kinds = field.hint?.accept ?? (field.many ? 'image,video' : 'image');
    if (kinds === 'any') return undefined;
    return kinds
        .split(',')
        .map((k) => `${k.trim()}/*`)
        .join(',');
}
