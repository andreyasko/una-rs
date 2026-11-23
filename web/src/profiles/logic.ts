/**
 * What a profile's page decides without the DOM (docs/web-member-profiles.md),
 * pure so scripts/test-profiles.mjs runs it in Node:
 *
 * - `friendship(relation)`: where the viewer stands with the profile as a
 *   friend, which picks the header's friend control.
 * - `after(relation, counts, action)`: what a press changes before una-rs
 *   answers, so the header shows it at once; `GET /profiles/{id}/connections`
 *   then replaces it with una-rs's word.
 * - `sectionPath(…)`: the list a section shows, page by page (which section
 *   an address names is address.ts's).
 * - `editBody(hints, values, form)`: the `PATCH /profiles/{id}` body from the
 *   edit form: only what changed, the site's fields as entries of `fields`
 *   with their type, a field emptied sent as `null`.
 */

export type Relation = {
    following: boolean;
    followed_by: boolean;
    friends: boolean;
    request_sent: boolean;
    request_received: boolean;
    blocking: boolean;
    muting: boolean;
};

export type Counts = { followers: number; following: number; friends: number };

export type Friendship = 'none' | 'sent' | 'received' | 'friends';

export function friendship(r: Relation): Friendship {
    if (r.friends) return 'friends';
    if (r.request_received) return 'received';
    if (r.request_sent) return 'sent';
    return 'none';
}

export type Action = 'follow' | 'unfollow' | 'befriend' | 'accept' | 'unfriend' | 'cancel' | 'decline' | 'mute' | 'unmute' | 'block' | 'unblock';

/**
 * What `action` changes, as una-rs does it: friends follow each other, so
 * accepting follows too; ending a friendship or a request leaves follows as
 * they were; a block ends following both ways and the friendship (and its
 * requests). What a guess can't know (a request sent to someone who had
 * asked first, which una-rs answers as friends) is the answer's to settle.
 */
export function after(r: Relation, c: Counts, action: Action): { relation: Relation; counts: Counts } {
    const relation = { ...r };
    const counts = { ...c };
    const follow = (on: boolean) => {
        if (relation.following !== on) counts.followers = Math.max(0, counts.followers + (on ? 1 : -1));
        relation.following = on;
    };
    switch (action) {
        case 'follow':
            follow(true);
            break;
        case 'unfollow':
            follow(false);
            break;
        case 'befriend':
            if (relation.request_received) return after(r, c, 'accept');
            relation.request_sent = true;
            break;
        case 'accept':
            relation.request_received = false;
            relation.request_sent = false;
            if (!relation.friends) counts.friends += 1;
            relation.friends = true;
            follow(true);
            if (!relation.followed_by) counts.following += 1;
            relation.followed_by = true;
            break;
        case 'unfriend':
        case 'cancel':
        case 'decline':
            if (relation.friends) counts.friends = Math.max(0, counts.friends - 1);
            relation.friends = false;
            relation.request_sent = false;
            relation.request_received = false;
            break;
        case 'mute':
        case 'unmute':
            relation.muting = action === 'mute';
            break;
        case 'block':
            follow(false);
            if (relation.followed_by) counts.following = Math.max(0, counts.following - 1);
            relation.followed_by = false;
            if (relation.friends) counts.friends = Math.max(0, counts.friends - 1);
            relation.friends = false;
            relation.request_sent = false;
            relation.request_received = false;
            relation.blocking = true;
            break;
        case 'unblock':
            relation.blocking = false;
            break;
    }
    return { relation, counts };
}

/** The friend-related press each standing offers, first the main one. */
export function friendActions(f: Friendship): Action[] {
    switch (f) {
        case 'none':
            return ['befriend'];
        case 'sent':
            return ['cancel'];
        case 'received':
            return ['accept', 'decline'];
        case 'friends':
            return ['unfriend'];
    }
}

/** Presses that ask first: they undo something the other person shares in. */
export const asksFirst = (action: Action): boolean => action === 'block' || action === 'unfriend';

/** Where a press is sent: the method and the path under `/profiles/{id}`. */
export function route(action: Action): { method: 'POST' | 'DELETE'; path: 'follow' | 'friend' | 'mute' | 'block' } {
    switch (action) {
        case 'follow':
        case 'unfollow':
            return { method: action === 'follow' ? 'POST' : 'DELETE', path: 'follow' };
        case 'befriend':
        case 'accept':
            return { method: 'POST', path: 'friend' };
        case 'unfriend':
        case 'cancel':
        case 'decline':
            return { method: 'DELETE', path: 'friend' };
        case 'mute':
        case 'unmute':
            return { method: action === 'mute' ? 'POST' : 'DELETE', path: 'mute' };
        case 'block':
        case 'unblock':
            return { method: action === 'block' ? 'POST' : 'DELETE', path: 'block' };
    }
}

// ---------- Sections ----------

// Which section an address names, and its address, are address.ts's (the member's page reads them alone).
import { profilePath } from '../app/embedded';
import type { ContentKind, Section } from './address';

/** A list of a section, first page or next: the connections' own routes, a kind's list by its author. */
export function sectionPath(profile: string, section: Section, kind: ContentKind, cursor: string | null): string | null {
    const id = encodeURIComponent(profile);
    const more = cursor ? `&cursor=${encodeURIComponent(cursor)}` : '';
    if (section === 'followers' || section === 'following' || section === 'friends') return `/profiles/${id}/${section}?limit=20${more}`;
    if (section === 'content') return `/${kind}?author=${id}&limit=20${more}`;
    return null;
}

/**
 * Where "Message" goes: the messenger's address, `/messages` (addresses go by the content's name), with the
 * profile to write to as UNA's parameter (`page.php?i=messenger&profile_id=`). The messenger isn't the member
 * app's yet; the gate sends it on.
 */
export const messageHref = (profile: string): string => `/messages?profile_id=${encodeURIComponent(profile)}`;

/** The profile's address to share: its page on this site, by its type (`/people/12`). */
export const shareUrl = (origin: string, profile: { id: string; kind?: string | null }): string => origin + profilePath({ id: encodeURIComponent(profile.id), kind: profile.kind });

// ---------- Editing ----------

/** A field of the edit form as `GET /forms/identity.profile` hints it. */
export type EditHint = {
    field: string;
    widget: string;
    label_key?: string | null;
    required?: boolean;
    choices?: { value: string; label_key: string }[];
    entry?: { list: string; name: string; value_type: string } | null;
    audience?: { default: string; choices: string[] } | null;
};

/** What a form holds, as `FormData` gives it. */
export type Values = { get(name: string): unknown; getAll(name: string): unknown[] };

/** The profile's own properties the form edits, sent as themselves; the rest are entries. */
const OWN = ['display_name', 'handle', 'about', 'visible_to', 'contactable_by'];

const text = (v: unknown): string => (typeof v === 'string' ? v : '');

/** The field's current value as the form holds it: what `values` says, in the shape its widget writes. */
export function current(hint: EditHint, values: Record<string, unknown> | null | undefined): unknown {
    return values?.[hint.field] ?? null;
}

/** Rich text as the text box shows it: the words, with paragraphs as blank lines. */
export function richToText(html: string): string {
    return html
        .replace(/<\/(p|li|h[1-6]|blockquote|pre)>/gi, '\n\n')
        .replace(/<br\s*\/?>/gi, '\n')
        .replace(/<[^>]*>/g, '')
        .replace(/&nbsp;/g, ' ')
        .replace(/&lt;/g, '<')
        .replace(/&gt;/g, '>')
        .replace(/&quot;/g, '"')
        .replace(/&#39;/g, "'")
        .replace(/&amp;/g, '&')
        .replace(/\n{3,}/g, '\n\n')
        .trim();
}

const escape = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
/** Plain text as rich text: each paragraph a `<p>`, escaped, so this never sends markup of its own. */
export const textToRich = (s: string): string =>
    s
        .split(/\n{2,}/)
        .map((p) => p.trim())
        .filter(Boolean)
        .map((p) => `<p>${escape(p).replace(/\n/g, '<br>')}</p>`)
        .join('');

/** The value of one entry from the form, tagged with its type; null when the form holds none. */
export function entryValue(type: string, name: string, form: Values): Record<string, unknown> | null {
    if (type === 'multi_select' || type === 'checkboxes') {
        const chosen = form.getAll(name).filter((v): v is string => typeof v === 'string' && v !== '');
        return chosen.length ? { type, values: chosen } : null;
    }
    if (type === 'boolean') return { type, value: !!form.get(name) };
    if (type === 'range') {
        const min = text(form.get(`${name}.min`)).trim();
        const max = text(form.get(`${name}.max`)).trim();
        return min && max && Number.isFinite(Number(min)) && Number.isFinite(Number(max)) ? { type, min: Number(min), max: Number(max) } : null;
    }
    const v = text(form.get(name)).trim();
    if (!v) return null;
    if (type === 'number') return Number.isFinite(Number(v)) ? { type, value: Number(v) } : null;
    if (type === 'datetime') {
        const at = new Date(v);
        return Number.isNaN(at.getTime()) ? null : { type, value: at.toISOString() };
    }
    if (type === 'rich_text') return { type, value_html: textToRich(v) };
    return { type, value: v };
}

/** An entry's value as `values` holds it, in the same tagged shape, to tell whether the form changed it. */
export function heldValue(type: string, held: unknown): Record<string, unknown> | null {
    if (held === null || held === undefined || held === '') return null;
    if (type === 'multi_select' || type === 'checkboxes') return Array.isArray(held) && held.length ? { type, values: held.map(String) } : null;
    if (type === 'boolean') return { type, value: held === true };
    if (type === 'range') {
        const r = held as { min?: number; max?: number };
        return typeof r.min === 'number' && typeof r.max === 'number' ? { type, min: r.min, max: r.max } : null;
    }
    if (type === 'number') return typeof held === 'number' ? { type, value: held } : null;
    if (type === 'datetime') {
        // To the minute, as the form's field holds it.
        const at = new Date(String(held));
        at.setSeconds(0, 0);
        return Number.isNaN(at.getTime()) ? null : { type, value: at.toISOString() };
    }
    if (type === 'rich_text') return { type, value_html: textToRich(richToText(String(held))) };
    return { type, value: String(held) };
}

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

/**
 * The `PATCH /profiles/{id}` body: what the form changed and nothing else. The name, handle, about and the two
 * audiences as themselves (an emptied handle is `null`, which removes it); the site's fields as entries of
 * their list, with their type, `null` for one emptied, and the audience chosen for a value when it changed.
 * Empty when nothing changed.
 */
export function editBody(hints: EditHint[], values: Record<string, unknown> | null | undefined, form: Values): Record<string, unknown> {
    const body: Record<string, unknown> = {};
    for (const hint of hints) {
        if (hint.widget === 'hidden') continue;
        if (OWN.includes(hint.field)) {
            const now = text(form.get(hint.field));
            const was = text(values?.[hint.field] ?? '');
            const value = hint.field === 'about' ? now.trim() : now.trim();
            if (value === was.trim()) continue;
            body[hint.field] = hint.field === 'handle' && value === '' ? null : value;
            continue;
        }
        if (!hint.entry) continue;
        const type = hint.entry.value_type;
        const value = entryValue(type, hint.field, form);
        const held = heldValue(type, values?.[hint.field]);
        const entry: Record<string, unknown> = { field: hint.entry.name };
        // An unticked box for a value never set is no change: it stays unset rather than becoming "no".
        const untouched = type === 'boolean' && held === null && value?.value === false;
        if (!untouched && !same(value, held)) entry.value = value;
        if (hint.audience) {
            const chosen = text(form.get(`${hint.field}.audience`));
            const was = text(values?.[`${hint.field}.audience`] ?? hint.audience.default);
            if (chosen && chosen !== was) entry.audience = chosen;
        }
        if (Object.keys(entry).length === 1) continue;
        const list = (body[hint.entry.list] ??= []) as unknown[];
        list.push(entry);
    }
    return body;
}

/** The choices a select of the profile's own offers: the schema's enum for an audience, in its order. */
export function ownChoices(schema: unknown, field: string): string[] {
    const s = schema as { properties?: Record<string, { oneOf?: { $ref?: string; enum?: string[] }[]; enum?: string[] }>; $defs?: Record<string, { enum?: string[] }> } | null;
    const prop = s?.properties?.[field];
    if (!prop) return [];
    if (prop.enum) return prop.enum;
    for (const one of prop.oneOf ?? []) {
        if (one.enum) return one.enum;
        const ref = one.$ref?.match(/^#\/\$defs\/(.+)$/)?.[1];
        if (ref && s?.$defs?.[ref]?.enum) return s.$defs[ref].enum!;
    }
    return [];
}

/** Where una-rs puts its problems with a field: its own name, or `<list>.<name>` for an entry. */
export const errorField = (hint: EditHint): string => (hint.entry ? `${hint.entry.list}.${hint.entry.name}` : hint.field);
