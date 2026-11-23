/**
 * A post being written, kept in this browser until it is sent: per account
 * and per profile, so switching the profile a session acts as shows that
 * profile's own draft and never posts one's words as another.
 *
 * What is kept: the text as the editor wrote it out (compose/rich.ts), the
 * audience and the poll. Uploads aren't: una-rs deletes one that isn't
 * attached within the site's time limit, so a kept id would name nothing.
 *
 * On a shared computer: signing out removes every draft
 * (`forgetDrafts()`, from app/auth.ts), and so does another account signing
 * in (`forgetDrafts(keep)`, from the composer when it opens). A session that
 * ends by itself (expired, signed out elsewhere) leaves the draft, so that
 * signing in again finds it; it is then readable in this browser's storage
 * until someone signs in or out here, or it is `MAX_AGE` old
 * (docs/web-member-compose.md, "Open questions").
 *
 * Storage may be missing or throw (private windows): nothing is kept then,
 * and the composer works the same.
 */
export type DraftPoll = { question: string; options: string[]; hidden_results: boolean };
export type Draft = { html: string; audience: string | null; roles: string[]; poll: DraftPoll | null; at: number };

/** What `localStorage` gives; tests pass their own. */
export type Store = Pick<Storage, 'getItem' | 'setItem' | 'removeItem' | 'key' | 'length'>;

const PREFIX = 'una.draft.';
/** A draft older than this is dropped when read: thirty days. */
export const MAX_AGE = 30 * 24 * 60 * 60 * 1000;
/** The longest text kept: what una-rs takes for a post's HTML. */
const MAX_HTML = 40_000;

const safe = (part: string) => part.replace(/[^A-Za-z0-9_-]/g, '');
/** Where a draft is kept: `slot` is `new`, or `new-<group>` for a post into a group. */
export const draftKey = (account: string, profile: string, slot: string) => `${PREFIX}${safe(account)}.${safe(profile)}.${safe(slot)}`;

function store(): Store | null {
    try {
        return typeof localStorage === 'undefined' ? null : localStorage;
    } catch {
        return null;
    }
}

const isPoll = (p: unknown): p is DraftPoll =>
    !!p && typeof p === 'object' && typeof (p as DraftPoll).question === 'string' && Array.isArray((p as DraftPoll).options) && (p as DraftPoll).options.every((o) => typeof o === 'string');

/** The draft at `key`, or null: none, one too old, or something that isn't one. */
export function readDraft(key: string, now = Date.now(), s: Store | null = store()): Draft | null {
    try {
        const raw = s?.getItem(key);
        if (!raw) return null;
        const d = JSON.parse(raw) as Partial<Draft> | null;
        if (!d || typeof d.html !== 'string' || typeof d.at !== 'number' || now - d.at > MAX_AGE || d.html.length > MAX_HTML) {
            s?.removeItem(key);
            return null;
        }
        return {
            html: d.html,
            audience: typeof d.audience === 'string' ? d.audience : null,
            roles: Array.isArray(d.roles) ? d.roles.filter((r): r is string => typeof r === 'string') : [],
            poll: isPoll(d.poll) ? { question: d.poll.question, options: d.poll.options.slice(0, 10), hidden_results: !!d.poll.hidden_results } : null,
            at: d.at,
        };
    } catch {
        return null;
    }
}

/** Whether a draft holds anything worth keeping. */
export const draftEmpty = (d: Pick<Draft, 'html' | 'poll'>) => !d.html && !(d.poll && (d.poll.question.trim() || d.poll.options.some((o) => o.trim())));

/** Keeps `draft` at `key`; an empty one, or null, removes it. */
export function writeDraft(key: string, draft: Omit<Draft, 'at'> | null, now = Date.now(), s: Store | null = store()): void {
    try {
        if (!draft || draftEmpty(draft) || draft.html.length > MAX_HTML) s?.removeItem(key);
        else s?.setItem(key, JSON.stringify({ ...draft, at: now }));
    } catch {
        // Not kept: a full or blocked storage.
    }
}

/** Removes every draft in this browser, or every one but `keepAccount`'s. */
export function forgetDrafts(keepAccount?: string, s: Store | null = store()): void {
    try {
        if (!s) return;
        const keep = keepAccount ? `${PREFIX}${safe(keepAccount)}.` : null;
        const gone: string[] = [];
        for (let i = 0; i < s.length; i++) {
            const key = s.key(i);
            if (key?.startsWith(PREFIX) && !(keep && key.startsWith(keep))) gone.push(key);
        }
        for (const key of gone) s.removeItem(key);
    } catch {
        // Storage that can't be read holds nothing to forget.
    }
}
