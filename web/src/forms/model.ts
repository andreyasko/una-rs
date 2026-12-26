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
 * - A new item sends what differs from the schema's defaults, whether the
 *   member set it or the form started there (a group from the address, the
 *   member's own audience): what is shown is what is sent. An edit (a form
 *   with `values`) sends what changed.
 * - Times are typed as the clock shows them in the form's own time zone (an
 *   event's `timezone`), else the browser's, and sent as instants.
 */
import type { FieldError, Schemas } from '../app/api';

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

/**
 * Whether a choice may be left empty: a nullable field, or an optional one with no default (una-rs then picks). One
 * with a default starts on it, so an empty choice would mean nothing; neither would one of an item that has a status
 * or an audience already, where `null` leaves it as it is.
 */
export const clearable = (field: Field, editing = false): boolean => {
    if (editing && enumOf(field).length) return false;
    return field.nullable || (!field.required && field.prop.default === undefined);
};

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
        // A field shown only for a value of another (a scheduled post's time) is what that value needs.
        out.push({ name, widget, hint, prop, nullable, required: required.has(name) || !!hint?.required || name in SHOWN_WHILE, many: prop.type === 'array' });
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

/**
 * Where an item is: outside any group, in a public group, or in one only its members see (closed and secret ones,
 * and one the viewer isn't in, which says nothing of itself).
 */
export type Place = 'none' | 'public' | 'members';

/** The audiences una-rs keeps as they are in a group (modules/groups, `effective_audience`): any other becomes its members. */
const IN_GROUP: Record<Exclude<Place, 'none'>, ReadonlySet<string>> = {
    public: new Set(['public', 'members', 'context', 'selected']),
    members: new Set(['context', 'selected']),
};

/** Of `audiences`, those an item may be given at `place`; the one it has (`current`) is always among them. */
export function audiencesAt(audiences: string[], place: Place, current?: unknown): string[] {
    return audiences.filter((a) => a === current || (place === 'none' ? a !== 'context' : IN_GROUP[place].has(a)));
}

/** What una-rs gives a new item in a group when nothing is asked for; outside one it is the member's own default. */
export const audienceIn = (place: Exclude<Place, 'none'>): string => (place === 'public' ? 'public' : 'context');

/**
 * The statuses to offer: a new item can't start hidden, and one that is out (or was, and is hidden) can't go back to
 * a draft or a schedule.
 */
export function statusesFor(statuses: string[], current: unknown, editing: boolean): string[] {
    if (!editing) return statuses.filter((s) => s !== 'hidden');
    const out = current === 'published' || current === 'hidden';
    return out ? statuses.filter((s) => s !== 'draft' && s !== 'scheduled') : statuses;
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

/** Whether the browser knows `zone`, so times can be read in it. */
export function knownZone(zone: string): boolean {
    try {
        new Intl.DateTimeFormat('en-US', { timeZone: zone });
        return true;
    } catch {
        return false;
    }
}

/** What clocks in `zone` show at `ms`, as if it were UTC. */
function wallAt(ms: number, zone: string): number {
    const parts: Record<string, number> = {};
    const format = new Intl.DateTimeFormat('en-US', { timeZone: zone, hourCycle: 'h23', year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: 'numeric', second: 'numeric' });
    for (const p of format.formatToParts(ms)) parts[p.type] = Number(p.value);
    return Date.UTC(parts.year!, parts.month! - 1, parts.day, parts.hour, parts.minute, parts.second);
}

/** An ISO time as `datetime-local` holds it, by the clocks of `zone`. */
export function toZonedInput(iso: unknown, zone: string): string {
    if (typeof iso !== 'string' || !iso) return '';
    const ms = Date.parse(iso);
    if (Number.isNaN(ms)) return '';
    const d = new Date(wallAt(ms, zone));
    return `${String(d.getUTCFullYear()).padStart(4, '0')}-${pad(d.getUTCMonth() + 1)}-${pad(d.getUTCDate())}T${pad(d.getUTCHours())}:${pad(d.getUTCMinutes())}`;
}

const DAY = 86_400_000;

/**
 * The instant a `datetime-local` value is by the clocks of `zone`, as ISO; `null` for one that is no time. An hour
 * clocks show twice is the first of the two, and one they skip is as far past the change, as `new Date` has it.
 */
export function fromZonedInput(text: string, zone: string): string | null {
    const wall = /^\d{4,}-\d\d-\d\dT\d\d:\d\d/.test(text) ? Date.parse(`${text}Z`) : NaN;
    if (Number.isNaN(wall)) return null;
    const offset = (ms: number) => wallAt(ms, zone) - ms;
    const before = wall - offset(wall - DAY);
    const fits = [before, wall - offset(wall + DAY)].filter((ms) => wallAt(ms, zone) === wall);
    return new Date(fits.length ? Math.min(...fits) : before).toISOString();
}

/** The zone a form's times are in: its `timezone` field's, else the browser's. */
export function zoneOf(values: Record<string, unknown>): string {
    const named = typeof values.timezone === 'string' ? values.timezone.trim() : '';
    return named && knownZone(named) ? named : localZone() || 'UTC';
}

export type Poll = { question: string; options: string[]; hidden_results: boolean };

/** What a field holds while it is edited, from an edited item's value, the query's preset or the schema's default. */
export function startValue(field: Field, given: unknown, zone: string): unknown {
    switch (field.widget) {
        case 'toggle':
            return typeof given === 'boolean' ? given : field.prop.default === true;
        case 'media':
            if (field.many) return Array.isArray(given) ? given.map(String) : [];
            return given == null ? '' : String(given);
        case 'poll':
            return null;
        case 'date_time':
            return toZonedInput(given, zone);
        default:
            if (given == null) return field.prop.default == null ? (field.name === 'timezone' ? localZone() : '') : String(field.prop.default);
            return String(given);
    }
}

/** The starting values of every field, and of an audience's roles. */
export function startValues(fields: Field[], form: Pick<Form, 'values'>, preset: Record<string, string> = {}): Record<string, unknown> {
    const values: Record<string, unknown> = {};
    const zone = zoneOf(form.values ?? {});
    for (const f of fields) values[f.name] = startValue(f, form.values ? form.values[f.name] : preset[f.name], zone);
    values.selected_roles = Array.isArray(form.values?.selected_roles) ? form.values.selected_roles : [];
    return values;
}

/** The widgets whose value is words. */
const WORDS: ReadonlySet<string> = new Set(['text', 'textarea', 'rich_text', 'email']);

/** A field's value as una-rs takes it, a time read in `zone`; `undefined` leaves it out. */
export function bodyValue(field: Field, value: unknown, zone: string, editing = false): unknown {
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
    // Text taken out of an item is sent as empty text: `null` in an edit leaves it as it is. A handle is taken away
    // with `null`, as una-rs documents.
    if (empty && editing && field.name === 'handle') return null;
    if (empty) return field.required || (editing && WORDS.has(field.widget)) ? '' : field.nullable ? null : undefined;
    if (field.widget === 'number') return Number(text.trim());
    if (field.widget === 'date_time') return fromZonedInput(text, zone) ?? text;
    if (field.widget === 'select' || field.widget === 'context' || field.widget === 'radio') return text.trim();
    return text;
}

/** What una-rs takes a field left out of a new item to be: the schema's default, else nothing. */
const unsent = (field: Field): unknown => {
    const given = field.prop.default;
    if (field.widget === 'toggle') return given === true;
    if (field.widget === 'media' || field.widget === 'poll') return null;
    return given ?? '';
};

/**
 * The body of a submit. A new item sends a required field always (so una-rs says what it lacks) and another when it
 * isn't what una-rs would take it to be, also one the form started with; an edit only what changed. Fields not shown
 * (a time to publish while the post isn't scheduled) aren't sent. `selected_roles` goes with the audience `selected`:
 * for an item that has it already, only once the roles are others, so friends picked elsewhere stay.
 */
export function bodyOf(fields: Field[], values: Record<string, unknown>, start: Record<string, unknown>, editing: boolean): Record<string, unknown> {
    const body: Record<string, unknown> = {};
    const zone = zoneOf(values);
    for (const f of fields) {
        if (!applies(f, values)) continue;
        const value = bodyValue(f, values[f.name], zone, editing);
        if (value === undefined) continue;
        const before = editing ? bodyValue(f, start[f.name], zoneOf(start), editing) : bodyValue(f, unsent(f), zone);
        const same = JSON.stringify(value) === JSON.stringify(before);
        if (same && (editing || !f.required)) continue;
        body[f.name] = value;
    }
    if (values.audience === 'selected' && Array.isArray(values.selected_roles)) {
        const kept = editing && start.audience === 'selected' && JSON.stringify(values.selected_roles) === JSON.stringify(start.selected_roles);
        if (!kept) body.selected_roles = values.selected_roles;
    }
    return body;
}

/** The largest whole number a schema's `format` holds. */
const LARGEST: Record<string, number> = { int32: 2 ** 31 - 1, int64: Number.MAX_SAFE_INTEGER };

/**
 * What is wrong with the values that una-rs couldn't say by field: it takes a body whose date is empty or whose
 * number isn't whole for no body at all (`invalid_body`), which names nothing. Each comes as its own field's error
 * would. `unread` names the fields holding something the browser can't read (forms/unfinished.ts). Text una-rs
 * checks itself, so an empty title is among them only beside another. `start` is what an edit began with: a zone the
 * browser doesn't know stays with the item while neither it nor a time told in it changes.
 */
export function problemsOf(fields: Field[], values: Record<string, unknown>, unread: readonly string[], start?: Record<string, unknown>): FieldError[] {
    const zoned = fields.filter((f) => f.name === 'timezone' || (f.widget === 'date_time' && !f.hint?.entry));
    const zoneKept = !!start && zoned.every((f) => String(values[f.name] ?? '') === String(start[f.name] ?? ''));
    const found: { field: string; code: string; ours: boolean }[] = [];
    for (const f of fields) {
        if (!applies(f, values)) continue;
        const add = (code: string, ours = true) => found.push({ field: f.name, code, ours });
        if (unread.includes(f.name)) {
            add('unfinished');
            continue;
        }
        if (f.widget === 'toggle' || f.widget === 'poll' || f.widget === 'media') continue;
        const text = String(values[f.name] ?? '').trim();
        if (!text) {
            if (f.required) add('required', !WORDS.has(f.widget));
        } else if (f.widget === 'number') {
            const n = Number(text);
            const most = f.prop.maximum ?? LARGEST[f.prop.format ?? ''] ?? Infinity;
            if (Number.isNaN(n)) add('unfinished');
            else if (f.prop.type === 'integer' && !Number.isInteger(n)) add('not_integer');
            else if (n > most || n < (f.prop.minimum ?? -most)) add('out_of_range');
        } else if (f.name === 'timezone' && !zoneKept && !knownZone(text)) add('invalid_timezone');
    }
    return found.some((e) => e.ours) ? found.map(({ field, code }) => ({ field, code, message: '' })) : [];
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

/** Where Cancel goes when nothing of the app is behind the form: the item being edited, else its kind's list. */
export function leavePath(form: Pick<Form, 'name' | 'action'>, editing: boolean): string {
    const module = form.name.split('.')[0] ?? '';
    if (!PAGES.has(module)) return '/';
    const id = editing ? /\/(\d+)$/.exec(form.action)?.[1] : undefined;
    return id ? `/${module}/${id}` : `/${module}`;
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
