/**
 * What stage 4l's sections decide (docs/web-member-settings.md): the
 * audiences Privacy offers and the fields it lists, the body that changes one
 * field's audience, the new profile's body, which of the account's profiles
 * may be deleted, what may keep the account from being deleted, the word
 * deletion asks for, and what Download your data shows of the export. Apart from model.ts, which the confirm dialog loads, so
 * the dialog doesn't carry these. Pure, with no imports, so
 * scripts/test-settings.mjs runs it in Node.
 */

// ---------- Privacy ----------

/** Who may see a profile, or a field's value, and who may contact it, in the order choosers list them. */
export const FIELD_AUDIENCES = ['public', 'members', 'followers', 'friends', 'private'] as const;
/** The audiences a new post may start from (`ContentDefaults`): a group's and picked ones need a group or picks. */
export const DEFAULT_AUDIENCES = FIELD_AUDIENCES;

/** A field of a form as `GET /forms/…` hints it: what Privacy and the new profile's form need of it. */
export type FormHint = {
    field: string;
    widget: string;
    label_key?: string | null;
    required?: boolean;
    choices?: { value: string; label_key: string }[];
    entry?: { list: string; name: string; value_type: string } | null;
    audience?: { default: string; choices: string[] } | null;
    when?: { field: string; equals: string } | null;
};

/** The fields whose value has an audience the owner may choose, for the values the profile has: Privacy's rows, with the audience chosen. */
export function privacyFields(hints: readonly FormHint[], values: Record<string, unknown> | null | undefined): { hint: FormHint; audience: string }[] {
    const out: { hint: FormHint; audience: string }[] = [];
    for (const hint of hints) {
        if (!hint.audience || !hint.entry) continue;
        const value = values?.[hint.field];
        if (value === null || value === undefined || value === '' || (Array.isArray(value) && value.length === 0)) continue;
        const chosen = values?.[`${hint.field}.audience`];
        out.push({ hint, audience: typeof chosen === 'string' ? chosen : hint.audience.default });
    }
    return out;
}

/** The `PATCH /profiles/{id}` body that changes one field's audience and leaves its value as it is. */
export const fieldAudienceBody = (hint: FormHint, audience: string): Record<string, unknown> => ({ [hint.entry!.list]: [{ field: hint.entry!.name, audience }] });

// ---------- A new profile ----------

/** What a form holds, as `FormData` gives it. */
export type FormValues = { get(name: string): unknown; getAll(name: string): unknown[] };

const typed = (values: FormValues, name: string): string => {
    const v = values.get(name);
    return typeof v === 'string' ? v.trim() : '';
};

/** Whether a field is shown: one with a condition (the profile's kind), only while that field has that value. */
export const shownFor = (hint: FormHint, values: FormValues): boolean => !hint.when || values.get(hint.when.field) === hint.when.equals;

/** The fields of the profile's own the new profile's form sends as themselves; the site's are entries. */
const OWN = new Set(['kind', 'display_name', 'handle', 'visible_to', 'contactable_by']);

/** Plain text as rich text: each paragraph a `<p>`, its lines kept, escaped, so this never sends markup of its own. */
const textToRich = (s: string): string =>
    s
        .split(/\r?\n(?:\r?\n)+/)
        .map((p) => p.trim())
        .filter(Boolean)
        .map((p) => `<p>${p.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/\r?\n/g, '<br>')}</p>`)
        .join('');

/** One entry's value, tagged with its type; undefined when nothing was given. */
function entryValue(type: string, name: string, values: FormValues): Record<string, unknown> | undefined {
    if (type === 'multi_select' || type === 'checkboxes') {
        const chosen = values.getAll(name).filter((v): v is string => typeof v === 'string' && v !== '');
        return chosen.length ? { type, values: chosen } : undefined;
    }
    if (type === 'boolean') return values.get(name) ? { type, value: true } : undefined;
    if (type === 'range') {
        const min = typed(values, `${name}.min`);
        const max = typed(values, `${name}.max`);
        return min && max && Number.isFinite(Number(min)) && Number.isFinite(Number(max)) ? { type, min: Number(min), max: Number(max) } : undefined;
    }
    const v = typed(values, name);
    if (!v) return undefined;
    if (type === 'number') return Number.isFinite(Number(v)) ? { type, value: Number(v) } : undefined;
    if (type === 'datetime') {
        const at = new Date(v);
        return Number.isNaN(at.getTime()) ? undefined : { type, value: at.toISOString() };
    }
    if (type === 'rich_text') return { type, value_html: textToRich(v) };
    return { type, value: v };
}

/**
 * The `POST /profiles` body from the new profile's form: its kind, name, a handle only when given, its two
 * audiences, and the site's fields shown for its kind as entries of their list.
 */
export function newProfileBody(hints: readonly FormHint[], values: FormValues): Record<string, unknown> {
    const body: Record<string, unknown> = { kind: typed(values, 'kind'), display_name: typed(values, 'display_name') };
    const handle = typed(values, 'handle').replace(/^@/, '');
    if (handle) body.handle = handle;
    for (const own of ['visible_to', 'contactable_by']) {
        const v = typed(values, own);
        if (v) body[own] = v;
    }
    for (const hint of hints) {
        if (OWN.has(hint.field) || !hint.entry || hint.widget === 'hidden' || !shownFor(hint, values)) continue;
        const value = entryValue(hint.entry.value_type, hint.field, values);
        if (value === undefined) continue;
        const list = (body[hint.entry.list] ??= []) as unknown[];
        list.push({ field: hint.entry.name, value });
    }
    return body;
}

// ---------- Your profiles and your data ----------

export type ProfileLike = { id: string; kind: string };

/** The account's own profiles as Your profiles lists them: people and organizations, never a group. */
export const ownProfiles = <T extends ProfileLike>(profiles: readonly T[]): T[] => profiles.filter((p) => p.kind === 'person' || p.kind === 'organization');

/** Why a profile can't be deleted before it is pressed: the account's last profile goes only with the account. */
export const profileKept = (profiles: readonly ProfileLike[]): boolean => ownProfiles(profiles).length <= 1;

/**
 * What may keep the account from being deleted, said before the button: the site's last administrator and Studio's
 * last owner keep theirs (una-rs refuses with `last_admin`, `last_owner`); only una-rs knows whether they are the last.
 */
export function deletionHolds(me: { roles: readonly string[]; studio_roles: readonly string[] }): { admin: boolean; owner: boolean } {
    return { admin: me.roles.includes('admin'), owner: me.studio_roles.includes('owner') };
}

/** Whether what was typed is the word deletion asks for, whatever its case and the spaces around it. */
export const typedWord = (typed: string, word: string): boolean => typed.trim().toLocaleLowerCase() === word.trim().toLocaleLowerCase() && word.trim() !== '';

// ---------- Your data: the export (S3) ----------

/** What `GET /me/export` answers, as far as Your data reads it. */
export type ExportLike = {
    export: { state: 'building' | 'ready' | 'failed'; expires_at: string | null; download_url: string | null } | null;
    next_request_at: string | null;
};

/**
 * What Download your data shows: nothing asked for yet (or what was is gone), being built, ready or failed; whether
 * another may be asked for now (not while one is built, nor for a day after the last that didn't fail: una-rs says
 * when in `next_request_at`, which a copy deleted early still counts toward), and when; and whether the copy may be
 * deleted now (a ready one, beside Download: one being built can't be, and a failed one has nothing to delete).
 */
export function exportView(my: ExportLike, now: number): { state: 'none' | 'building' | 'ready' | 'failed'; canAsk: boolean; canDelete: boolean; nextAt: string | null } {
    const e = my.export;
    const gone = e?.state === 'ready' && e.expires_at !== null && Date.parse(e.expires_at) <= now;
    const state = !e || gone ? 'none' : e.state;
    const nextAt = my.next_request_at !== null && Date.parse(my.next_request_at) > now ? my.next_request_at : null;
    return { state, canAsk: state !== 'building' && nextAt === null, canDelete: state === 'ready', nextAt };
}

/** The download's address as this app reaches una-rs (its own origin, as every request): the link's path, or null for any other link. */
export function downloadPath(url: string | null | undefined): string | null {
    if (!url) return null;
    try {
        const u = new URL(url, 'http://localhost');
        return u.pathname === '/api/v1/me/export/download' ? u.pathname + u.search : null;
    } catch {
        return null;
    }
}
