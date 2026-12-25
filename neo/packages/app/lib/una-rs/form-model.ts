/**
 * What a form from una-rs (`/forms/{name}`) holds and sends, apart from the
 * components that draw it so node can test it: its fields from the body's JSON
 * Schema and hints, what each starts at in the form state, and the body a
 * submit sends.
 */
import type { Schema } from 'una-rs-client';
import type { Accept } from 'app/components/una-rs/media';
import { audienceStateKey, entryInput, stateKey } from './fields.ts';
import { isZone, isoToWall, wallToIso } from './zoned-time.ts';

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
    /** Shown and sent only while another field has a value. */
    when?: Schema<'FieldCondition'> | null;
};

/** Whose holders see an item with the audience `selected`; no hint names it, so it is drawn under the audience. */
export const ROLES = 'selected_roles';

/** When an item goes out: asked for, and needed, only while its status says it's scheduled. */
const PUBLISH_AT = 'publish_at';

/**
 * The statuses to offer: a new item can't start hidden, and one that is out (or was, and is hidden)
 * can't go back to a draft or a schedule.
 */
export function statusesFor(statuses: string[], current: unknown, editing: boolean): string[] {
    if (!editing) return statuses.filter((s) => s !== 'hidden');
    const out = current === 'published' || current === 'hidden';
    return out ? statuses.filter((s) => s !== 'draft' && s !== 'scheduled') : statuses;
}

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
    if (names.includes('audience') && !hinted.includes(ROLES)) {
        const others = names.filter((n) => n !== ROLES);
        names.splice(0, names.length, ...others.flatMap((n) => (n === 'audience' ? [n, ROLES] : [n])));
    }
    return names
        .filter((name) => properties[name])
        .map((name) => {
            const roles = name === ROLES;
            const scheduled = name === PUBLISH_AT && names.includes('status');
            const hint = form.fields.find((h) => h.field === name);
            const { prop, nullable } = resolveProp(schema, properties[name]!);
            return {
                name,
                key: stateKey(name),
                hint,
                widget: hint?.widget ?? (roles ? 'checkboxes' : inferWidget(prop)),
                prop,
                nullable,
                required: required.has(name) || !!hint?.required || scheduled,
                options: hint?.options ?? (roles ? '/content/audience-roles' : undefined),
                accept: hint?.accept as Accept | undefined,
                link: hint?.link ?? null,
                when: hint?.when ?? (roles ? { field: 'audience', equals: 'selected' } : scheduled ? { field: 'status', equals: 'scheduled' } : null),
            };
        });
}

/** Whether a field is shown, and so sent: a new profile's by its kind, the roles by the audience. */
export function applies(field: FieldDesc, fields: FieldDesc[], state: Record<string, unknown>): boolean {
    const when = field.when;
    if (!when) return true;
    const other = fields.find((f) => f.name === when.field);
    return String(state[other?.key ?? when.field] ?? '') === when.equals;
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

/**
 * The zone a form's times are in: the one in its `timezone` field, as an event's page shows them,
 * or the device's (`undefined`) for a form without one.
 */
function zoneOf(fields: FieldDesc[], state: Record<string, unknown>): string | undefined {
    const field = zoneField(fields);
    const zone = field && String(state[field.key] ?? '').trim();
    return isZone(zone) ? zone : undefined;
}

function zoneField(fields: FieldDesc[]): FieldDesc | undefined {
    return fields.find((f) => f.name === 'timezone' && !f.hint?.entry);
}

/** A field's value as NEO's field component takes it. */
function toFieldValue(field: FieldDesc, value: unknown, zone?: string): unknown {
    if (field.widget === 'poll') return EMPTY_POLL;
    if (field.widget === 'toggle') return value ? 1 : 0;
    if (field.widget === 'multi_select' || field.widget === 'checkboxes') return Array.isArray(value) ? value.map(String) : [];
    if (field.widget === 'range') {
        // NEO's double range keeps "min-max"; an unset one holds '' until a span is set.
        const range = value as { min?: unknown; max?: unknown } | null | undefined;
        return typeof range?.min === 'number' && typeof range?.max === 'number' ? `${range.min}-${range.max}` : '';
    }
    if (field.widget === 'media' && field.prop.type === 'array') return Array.isArray(value) ? value.map(String) : [];
    if (field.widget === 'date_time') return isoToWall(value, field.hint?.entry ? undefined : zone);
    if (value === null || value === undefined) return '';
    return typeof value === 'number' ? String(value) : value;
}

/** Fields whose text an edit empties with ''. */
const TEXTS: ReadonlySet<FieldDesc['widget']> = new Set(['text', 'textarea', 'rich_text']);

/**
 * A field's value as una-rs takes it; `undefined` leaves it out. In an edit most fields' `null` is
 * read as "not sent", so an emptied text is sent as '', which clears it or is refused under its
 * field. A handle is the exception: `null` takes it away, and '' isn't one.
 */
function toBodyValue(field: FieldDesc, value: unknown, { zone, editing }: { zone?: string; editing: boolean }): unknown {
    if (field.widget === 'poll') return pollBody(value);
    if (field.widget === 'toggle') return !!Number(value);
    if (field.widget === 'media' && field.prop.type === 'array') return Array.isArray(value) ? value : [];
    if (isBlank(field, value)) {
        if (editing && TEXTS.has(field.widget) && field.name !== 'handle') return '';
        return field.nullable ? null : field.required ? '' : undefined;
    }
    if (field.widget === 'number') return Number(value);
    if (field.widget === 'date_time') return wallToIso(String(value), zone);
    return value;
}

/** Whether a field holds nothing; a text's spaces are its own. */
function isBlank(field: FieldDesc, value: unknown): boolean {
    if (value === undefined || value === null) return true;
    return (field.widget === 'number' ? String(value).trim() : value) === '';
}

/** Where a field's audience is kept in the form state, beside its value. */
export function audienceKey(field: FieldDesc): string {
    return audienceStateKey(field.name);
}

/**
 * Whether a choice may be none, as an optional radio set's "None" button. An edit's choice from the
 * schema's own values (an audience, a status) may not: una-rs reads its `null` as "not sent".
 */
export function mayBeEmpty(field: FieldDesc, editing: boolean): boolean {
    if (field.widget !== 'select' && field.widget !== 'context' && field.widget !== 'radio') return false;
    if (editing && field.prop.enum && !field.hint?.entry) return false;
    return field.nullable || (!field.required && field.prop.default === undefined);
}

/**
 * Where an item is: in no group (`null`), in one, whose `visibility` says which audiences it keeps,
 * or not known yet (`undefined`).
 */
export type ItemGroup = { visibility?: Schema<'Visibility'> } | null | undefined;

/**
 * The audiences to offer an item, of all there are. A group keeps few of them and makes the others
 * its members (`context`): a public one keeps everyone and members too, and any keeps the people
 * its author picks. The audience an item has now (`present`) is always there.
 */
export function audiencesIn(all: string[], group: ItemGroup, present?: unknown): string[] {
    const kept = group?.visibility === 'public' ? ['public', 'members', 'context', 'selected'] : ['context', 'selected'];
    return all.filter((a) => a === present || (group === null ? a !== 'context' : !!group && kept.includes(a)));
}

/** The audience chosen, or what becomes of it where it isn't offered: the group's members, or una-rs's default outside one. */
export function settledAudience(chosen: string, offered: string[]): string {
    if (!chosen || offered.includes(chosen)) return chosen;
    return offered.includes('context') ? 'context' : '';
}

/** Who is signed in, as far as a form starts from them. */
type Viewer = { display_name?: string; email?: string } | false | null;

/**
 * What a new form's fields start with besides the schema's defaults: the group a "Post in this group"
 * link names (`?context_id=`), and, writing to the site, the name and email of who is signed in,
 * theirs to change.
 */
export function presetOf(form: Pick<FormDoc, 'name' | 'fields'>, query: Record<string, string>, viewer: Viewer): Record<string, unknown> {
    const named = form.fields.filter((f) => f.widget === 'context' && query[f.field]).map((f) => [f.field, query[f.field]]);
    const writer = form.name === 'contact.send' && viewer ? { name: viewer.display_name, email: viewer.email } : {};
    return { ...Object.fromEntries(named), ...writer };
}

/**
 * A form's words from una-rs's catalog, as UNA's forms word their fields:
 * `form.<form>.<rest>` (`form.groups.new.display_name`), then
 * `form.<module>.<rest>`, which a module's create and edit forms share,
 * then `form.<rest>`, the words every form uses (`form.audience`).
 * `rest` is a field (its label), `<field>.help` (the line under it) or
 * `<field>.<value>` (a choice).
 */
export function formWord(messages: Record<string, string>, formName: string, rest: string): string | undefined {
    return messages[`form.${formName}.${rest}`] ?? messages[`form.${formName.split('.')[0]}.${rest}`] ?? messages[`form.${rest}`];
}

/**
 * The line under a field. A form that words the field itself words its help too: the module's own
 * line may be about another field of the name, as the contact settings' email is not the one a
 * visitor types.
 */
export function helpWord(messages: Record<string, string>, formName: string, field: string): string | undefined {
    const own = `form.${formName}.${field}`;
    return own in messages ? messages[`${own}.help`] : formWord(messages, formName, `${field}.help`);
}

/**
 * The words a form has of its own in una-rs's catalog for its button (`form.<form>.submit`) or for
 * having gone through (`form.<form>.done`), as una-rs's web app reads them.
 */
export function ownWords(messages: Record<string, string>, formName: string, part: 'submit' | 'done'): string | undefined {
    return messages[`form.${formName}.${part}`];
}

/**
 * What una-rs found wrong with a field, in the viewer's language: the catalog's words for the code (`problem.<code>`),
 * as its web app says it, since `message` is always English. In English that message is kept, which says more
 * ("Use 5 to 250 characters."). `undefined` leaves a code the catalog doesn't word to the caller.
 */
export function refusalWord(messages: Record<string, string>, error: { code: string; message: string }, language: string): string | undefined {
    return /^en\b/i.test(language || 'en') ? undefined : messages[`problem.${error.code}`];
}

/** What the form state starts from: the edited item's `values`, or a new item's `preset` and the schema's defaults. */
export function startValues(fields: FieldDesc[], values: FormDoc['values'], preset: Record<string, unknown> = {}): Record<string, unknown> {
    // The device's zone where the item has none, or one the device doesn't know.
    const zone = isZone(values?.timezone) ? values.timezone : undefined;
    return Object.fromEntries(
        fields.flatMap((f) => {
            const given = values ? values[f.name] : (preset[f.name] ?? f.prop.default);
            // A new event starts in the viewer's own time zone.
            let value = f.name === 'timezone' && !given && !values ? localZone() : given;
            // A required choice with nothing chosen starts on its first, as its list shows it
            // (a new profile's kind), so the fields shown for it are there from the start.
            if (value == null && f.widget === 'select' && f.required && !f.nullable) value = f.prop.enum?.[0] ?? f.hint?.choices?.[0]?.value;
            const entries: [string, unknown][] = [[f.key, toFieldValue(f, value, zone)]];
            // Who sees it: as chosen before, or the field's default.
            if (f.hint?.audience) entries.push([audienceKey(f), values?.[`${f.name}.audience`] ?? f.hint.audience.default]);
            return entries;
        }),
    );
}

/** A form as it is submitted. */
type Submit = {
    fields: FieldDesc[];
    hidden?: Record<string, unknown>;
    data: Record<string, unknown>;
    initial: Record<string, unknown>;
    editing: boolean;
};

/**
 * The body a submit sends, from the form state (`data`) and what it started as (`initial`).
 * `hidden` fills fields that aren't shown.
 */
export function bodyOf({ fields, hidden = {}, data, initial, editing }: Submit): Record<string, unknown> {
    const body: Record<string, unknown> = {};
    const zone = zoneOf(fields, data);
    for (const field of fields) {
        if (field.name in hidden) {
            body[field.name] = hidden[field.name];
            continue;
        }
        if (!SHOWN.has(field.widget) || !applies(field, fields, data)) continue;
        const entry = field.hint?.entry;
        if (entry) {
            // A site-defined field: an entry of the body's list (`fields`), sent when its value or
            // its audience changed.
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
        const value = toBodyValue(field, data[field.key], { zone, editing });
        if (value === undefined) continue;
        // An edit sends what changed, and a new item what was set: una-rs
        // keeps or defaults the rest.
        // A time left alone in another zone is another time, so it goes with the zone.
        const before = editing
            ? toBodyValue(field, initial[field.key], { zone: zoneOf(fields, initial), editing })
            : toBodyValue(field, toFieldValue(field, field.prop.default), { zone, editing });
        const untouched = JSON.stringify(value) === JSON.stringify(before);
        if (untouched && (editing || !field.required)) continue;
        body[field.name] = value;
    }
    return body;
}

/** What a field holds that una-rs couldn't read at all, and so would refuse without naming the field. */
export type Wrong = { key: string; code: 'required' | 'number' | 'whole_number' | 'out_of_range' | 'invalid_timezone' };

/** Empty ones una-rs can't read: '' is no date, number or choice. An empty text it refuses by name itself. */
const READ: ReadonlySet<FieldDesc['widget']> = new Set(['date_time', 'date', 'number', 'select', 'radio', 'context']);

/**
 * What to say under fields before anything is sent: a body una-rs can't read is refused whole
 * (`invalid_body`), with no field named. Fields an edit leaves alone aren't looked at.
 */
export function checkForm({ fields, hidden = {}, data, initial, editing }: Submit): Wrong[] {
    const wrong: Wrong[] = [];
    const changed = (field: FieldDesc) => !editing || JSON.stringify(data[field.key]) !== JSON.stringify(initial[field.key]);
    const inZone: FieldDesc[] = [];
    for (const field of fields) {
        if (field.name in hidden || !SHOWN.has(field.widget) || !applies(field, fields, data)) continue;
        const value = data[field.key];
        const entry = !!field.hint?.entry;
        if (isBlank(field, value)) {
            // A site-defined field's entry is left out while empty, and una-rs names it.
            // One that only just came to be asked for is needed too, as a time is once an item is scheduled.
            const asker = field.when && fields.find((f) => f.name === field.when!.field);
            const asked = changed(field) || (!!asker && changed(asker));
            if (field.required && !entry && READ.has(field.widget) && asked) wrong.push({ key: field.key, code: 'required' });
            continue;
        }
        if (field.widget === 'date_time' && !entry) inZone.push(field);
        if (field.widget !== 'number' || !changed(field)) continue;
        const code = numberWrong(field.prop, Number(value));
        if (code) wrong.push({ key: field.key, code });
    }
    // Times can't be told in a zone that isn't one; an empty zone una-rs refuses by name.
    const zone = zoneField(fields);
    const typed = zone && String(data[zone.key] ?? '').trim();
    if (zone && typed && !isZone(typed) && [zone, ...inZone].some(changed)) wrong.push({ key: zone.key, code: 'invalid_timezone' });
    return wrong;
}

const INT32: [number, number] = [-(2 ** 31), 2 ** 31 - 1];

function numberWrong(prop: Prop, n: number): Wrong['code'] | null {
    const whole = prop.type === 'integer';
    if (!Number.isFinite(n) || (whole && !Number.isInteger(n))) return whole ? 'whole_number' : 'number';
    const [least, most] = prop.format === 'int32' ? INT32 : [Number.MIN_SAFE_INTEGER, Number.MAX_SAFE_INTEGER];
    return n < Math.max(least, prop.minimum ?? least) || n > Math.min(most, prop.maximum ?? most) ? 'out_of_range' : null;
}
