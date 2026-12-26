/**
 * Signing in through a provider (docs/sign-in-providers.md, O3), the parts
 * that are only decisions: where `?next=` may lead, what the tab keeps
 * between leaving for the provider and coming back, what the page the
 * provider sends the browser to does with what it was given, what may be
 * done after a refusal, and the sign-up forms' bodies. No DOM and no imports,
 * so scripts/test-external.mjs runs it as it is. The requests are in
 * auth.ts, the pages in pages/sign-in.tsx, pages/external.tsx and
 * pages/recover.tsx.
 */

/**
 * A path on this site, never another origin. It is read as a browser reads it, since a browser follows it:
 * `//evil.example` and `/\evil.example` name another host, and so does a slash, a tab and a slash, as browsers
 * drop tabs and line breaks from an address before reading it.
 */
export function safeNext(next: unknown): string {
    if (typeof next !== 'string' || !next.startsWith('/')) return '/';
    try {
        const here = 'http://this.invalid';
        const url = new URL(next, here);
        return url.origin === here ? url.pathname + url.search + url.hash : '/';
    } catch {
        return '/';
    }
}

/** The sign-in page's address that comes back to `next` afterwards. */
export function signInPath(next: string): string {
    const to = safeNext(next);
    return to === '/' ? '/sign-in' : `/sign-in?next=${encodeURIComponent(to)}`;
}

/** The provider's page to send the browser to: an http(s) address, or null (never `javascript:`, never a path). */
export function providerPage(authorizeUrl: unknown): string | null {
    if (typeof authorizeUrl !== 'string') return null;
    try {
        const url = new URL(authorizeUrl);
        return url.protocol === 'https:' || url.protocol === 'http:' ? url.href : null;
    } catch {
        return null;
    }
}

/** The `state` a provider's page was given: the tab knows its own sign-in by it. */
export function stateOf(authorizeUrl: string): string | null {
    try {
        return new URL(authorizeUrl).searchParams.get('state') || null;
    } catch {
        return null;
    }
}

export type Suggested = { display_name: string | null; email: string | null };
/** A step the callback's answer asked for, kept so a reload shows it again instead of a spent callback. */
export type Step =
    | { kind: 'code'; challenge: string }
    | { kind: 'signup'; token: string; expires_at: string; suggested: Suggested; email_required: boolean };

/**
 * What a trip to the provider is for: a sign-in (the default), a confirmation that it's the signed-in account's
 * owner (the confirm dialog), or a link from Sign-in and security (docs/web-member-settings.md).
 */
export type Purpose = 'sign_in' | 'confirm' | 'link';

/** What the tab keeps (in `sessionStorage`) of the sign-in it started. */
export type Pending = {
    provider: string;
    /** The provider's name as the button said it. */
    name: string;
    /** The secret `start` answered: only this tab can finish the sign-in. */
    flow: string;
    state: string;
    /** Where to go once signed in. */
    next: string;
    step?: Step;
    /** Absent for a sign-in. */
    purpose?: Purpose;
    /**
     * A confirmation in a window of its own: the tab that opened it answered for its state over the channel
     * (`una.external`), and is told how it ended there; the window then closes.
     */
    window?: boolean;
};

const text = (v: unknown): v is string => typeof v === 'string' && v !== '';

function parseStep(v: unknown): Step | undefined {
    if (!v || typeof v !== 'object') return undefined;
    const s = v as Record<string, unknown>;
    if (s.kind === 'code' && text(s.challenge)) return { kind: 'code', challenge: s.challenge };
    if (s.kind === 'signup' && text(s.token) && text(s.expires_at)) {
        const g = (s.suggested ?? {}) as Record<string, unknown>;
        return {
            kind: 'signup',
            token: s.token,
            expires_at: s.expires_at,
            suggested: { display_name: text(g.display_name) ? g.display_name : null, email: text(g.email) ? g.email : null },
            email_required: s.email_required === true,
        };
    }
    return undefined;
}

/** What was kept, read back: null for anything that isn't a whole record. */
export function parsePending(raw: string | null | undefined): Pending | null {
    if (!raw) return null;
    let v: unknown;
    try {
        v = JSON.parse(raw);
    } catch {
        return null;
    }
    if (!v || typeof v !== 'object') return null;
    const p = v as Record<string, unknown>;
    if (!text(p.provider) || !text(p.flow) || !text(p.state)) return null;
    const kept: Pending = { provider: p.provider, name: text(p.name) ? p.name : p.provider, flow: p.flow, state: p.state, next: safeNext(p.next), step: parseStep(p.step) };
    if (p.purpose === 'confirm' || p.purpose === 'link') kept.purpose = p.purpose;
    if (p.window === true && kept.purpose === 'confirm') kept.window = true;
    return kept;
}

/**
 * What the tabs say over the `una.external` channel about a confirmation in a window of its own. The window was
 * opened before the flow's secret existed, so its `sessionStorage` (copied at opening) doesn't hold it:
 * - `ask`: the window, back from the provider, asks who started the flow with this `state`;
 * - `flow`: the tab that did answers with what it keeps of it (never sent for any other state);
 * - `done`: the window's callback was answered, the session confirmed until `until`;
 * - `failed`: it was refused (`code`, `denied` when the person refused at the provider).
 */
export type ChannelMessage =
    | { type: 'ask'; state: string }
    | { type: 'flow'; state: string; pending: Pending }
    | { type: 'done'; state: string; until: string }
    | { type: 'failed'; state: string; code: string };

/** A message on the channel, read back: null for anything that isn't one whole. */
export function parseChannel(v: unknown): ChannelMessage | null {
    if (!v || typeof v !== 'object') return null;
    const m = v as Record<string, unknown>;
    if (!text(m.state)) return null;
    if (m.type === 'ask') return { type: 'ask', state: m.state };
    if (m.type === 'flow') {
        const pending = parsePending(JSON.stringify(m.pending ?? null));
        // Only a confirmation goes through a window, and only for the state asked about.
        return pending && pending.state === m.state && pending.purpose === 'confirm' ? { type: 'flow', state: m.state, pending: { ...pending, window: true } } : null;
    }
    if (m.type === 'done' && text(m.until)) return { type: 'done', state: m.state, until: m.until };
    if (m.type === 'failed' && text(m.code)) return { type: 'failed', state: m.state, code: m.code };
    return null;
}

/**
 * The state the callback page asks the other tabs about: one in the address that this tab didn't start (a window
 * opened for a confirmation has none of its own). Null when the tab has it, or the address carries none.
 */
export function unknownState(provider: string, search: string, pending: Pending | null): string | null {
    const state = new URLSearchParams(search).get('state');
    if (!state) return null;
    return pending && pending.provider === provider && pending.state === state ? null : state;
}

/** The provider a callback address names: `/auth/callback/google` is `google`. */
export function callbackProvider(pathname: string): string {
    const m = /^\/auth\/callback\/([^/]+)\/?$/.exec(pathname);
    if (!m) return '';
    try {
        return decodeURIComponent(m[1]);
    } catch {
        return '';
    }
}

/** What the page the provider sent the browser back to does. */
export type Arrival =
    /** A step asked for before a reload: shown again. */
    | { do: 'step'; step: Step }
    /** The code and state go to the API with this tab's secret. */
    | { do: 'callback'; code: string; state: string; flow: string }
    /** The provider says the person didn't approve (`error=access_denied`), or it failed there. */
    | { do: 'denied' }
    /** Nothing here finishes a sign-in: another tab's, an old address, one opened by hand. */
    | { do: 'lost' };

export function arrival(provider: string, search: string, pending: Pending | null): Arrival {
    const q = new URLSearchParams(search);
    const mine = pending !== null && pending.provider === provider;
    const state = q.get('state');
    const code = q.get('code');
    // An answer from the provider is for the sign-in it names, before anything kept of an older one.
    if (mine && state && state === pending.state) {
        if (q.get('error')) return { do: 'denied' };
        if (code && !pending.step) return { do: 'callback', code, state, flow: pending.flow };
    }
    if (mine && pending.step && (!state || state === pending.state)) return { do: 'step', step: pending.step };
    // The provider's error without this tab's state still says nobody was signed in.
    if (q.get('error') && !code) return { do: 'denied' };
    return { do: 'lost' };
}

/**
 * What may be done after the callback was refused, by the problem's code:
 * - `resend`: nothing answered, or the API turned the request away before reading it (too many at once): the
 *   same code and state may be posted again. If the first did arrive, the answer is `external_state_invalid`.
 * - `restart`: the state is spent (the callback spends it whatever comes next): only a new sign-in helps.
 * - `link`: an account has this email; the words say how to get into it.
 * - `stop`: starting again would end the same way (the provider is off, the site takes no accounts).
 */
export type Remedy = 'resend' | 'restart' | 'link' | 'stop';

const STOP = new Set(['provider_disabled', 'provider_unknown', 'external_signup_off', 'registration_closed', 'account_suspended', 'account_not_active', 'invite_required', 'external_identity_mismatch']);

export function remedy(status: number, code: string): Remedy {
    if (status === 0 || code === 'network' || code === 'rate_limited') return 'resend';
    if (status === 503 && code !== 'provider_unavailable') return 'resend';
    if (code === 'external_link_required') return 'link';
    if (STOP.has(code)) return 'stop';
    return 'restart';
}

/** A field of a form as `GET /forms/{name}` hints it: what this needs of it. */
export type Hint = {
    field: string;
    widget: string;
    label_key?: string | null;
    required?: boolean;
    choices?: { value: string; label_key: string }[];
    entry?: { list: string; name: string; value_type: string } | null;
    when?: { field: string; equals: string } | null;
};

/** The catalog keys a field's label may be under, the form's own words first (AGENTS.md, "Forms are worded in the catalog"). */
export function labelKeys(form: string, hint: Hint): string[] {
    if (hint.label_key) return [hint.label_key];
    const module = form.split('.')[0];
    return [`form.${form}.${hint.field}`, `form.${module}.${hint.field}`, `form.${hint.field}`];
}

/** Where the API's problems with a field are: its own name, or `<list>.<name>` for an entry of one of the body's arrays. */
export const errorField = (hint: Hint): string => (hint.entry ? `${hint.entry.list}.${hint.entry.name}` : hint.field);

/** What a form holds, as `FormData` gives it. */
export type Values = { get(name: string): unknown; getAll(name: string): unknown[] };

const typed = (values: Values, name: string): string => {
    const v = values.get(name);
    return typeof v === 'string' ? v.trim() : '';
};

/** Plain text as rich text: each paragraph a `<p>`, its lines kept, escaped, so this never sends markup of its own. */
const textToRich = (s: string): string =>
    s
        .split(/\r?\n(?:\r?\n)+/)
        .map((p) => p.trim())
        .filter(Boolean)
        .map((p) => `<p>${p.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/\r?\n/g, '<br>')}</p>`)
        .join('');

/** One entry's value, tagged with its type; undefined when nothing was given. */
function entryValue(type: string, name: string, values: Values): Record<string, unknown> | undefined {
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

/** Whether a field is shown: one with a condition, only while the field it names has that value. */
export const shown = (hint: Hint, values: Values): boolean => !hint.when || values.get(hint.when.field) === hint.when.equals;

/** The site's own fields of a sign-up, as entries of the body's arrays: those shown and given. */
function addEntries(body: Record<string, unknown>, hints: Hint[], values: Values): Record<string, unknown> {
    for (const hint of hints) {
        if (!hint.entry || hint.widget === 'hidden' || !shown(hint, values)) continue;
        const value = entryValue(hint.entry.value_type, hint.field, values);
        if (value === undefined) continue;
        const list = (body[hint.entry.list] ??= []) as unknown[];
        list.push({ field: hint.entry.name, value });
    }
    return body;
}

/**
 * The body of `POST /auth/external/complete` from the sign-up form: the name, a handle and an email only when
 * given (the email only when the provider gave none), and the site's own fields as entries of their array.
 */
export function signupBody(token: string, hints: Hint[], values: Values, emailRequired: boolean): Record<string, unknown> {
    const body: Record<string, unknown> = { token, display_name: typed(values, 'display_name') };
    const handle = typed(values, 'handle');
    if (handle) body.handle = handle;
    const email = typed(values, 'email');
    if (emailRequired && email) body.email = email;
    return addEntries(body, hints, values);
}

/**
 * The body of `POST /auth/register` from the sign-up page: the email, the password as it was typed (spaces are
 * part of it), the name, a handle only when given, the invitation's code when the link carried one, a session for
 * this browser, and the site's own fields as `signupBody` sends them.
 */
export function registerBody(hints: Hint[], values: Values, invite?: string | null): Record<string, unknown> {
    const password = values.get('password');
    const body: Record<string, unknown> = { email: typed(values, 'email'), password: typeof password === 'string' ? password : '', display_name: typed(values, 'display_name'), client: 'web' };
    const handle = typed(values, 'handle');
    if (handle) body.handle = handle;
    if (invite) body.invite = invite;
    return addEntries(body, hints, values);
}

/** A message with `{name}` arguments that are links: the words and the links in order. `mark` wraps a name so it can be found again. */
export const MARK = '\u0000';
export function noticeParts(message: string): { text?: string; link?: string }[] {
    return message
        .split(MARK)
        .map((part, i) => (i % 2 ? { link: part } : { text: part }))
        .filter((p) => p.link !== undefined || p.text !== '');
}
