/**
 * What Studio checks about language tags and messages before una-rs does,
 * by una-rs's own rules (`una_kernel::i18n`), so a slip is pointed out while
 * it is typed. The server decides; nothing here is trusted by it.
 */

/** Lower case with `-` between parts, as una-rs keeps language tags: `pt-br`. */
export function normalizeTag(tag: string): string {
    return tag.trim().replace(/_/g, '-').toLowerCase();
}

/** A normalized tag una-rs takes: a language of 2 or 3 letters and up to four parts of 1 to 8 letters and digits. */
export function wellFormedTag(tag: string): boolean {
    return /^[a-z]{2,3}(-[a-z0-9]{1,8}){0,4}$/.test(tag);
}

const RTL_LANGUAGES = ['ar', 'ckb', 'dv', 'fa', 'he', 'ks', 'nqo', 'ps', 'sd', 'syr', 'ug', 'ur', 'yi'];
const RTL_SCRIPTS = ['adlm', 'arab', 'hebr', 'nkoo', 'rohg', 'syrc', 'thaa'];
const LTR_SCRIPTS = ['cyrl', 'deva', 'latn'];

/** Whether a tag's language is written right to left: by its script part when it has one (`ku-arab`), else by its language. */
export function writtenRightToLeft(tag: string): boolean {
    const [language = '', ...parts] = normalizeTag(tag).split('-');
    for (const part of parts) {
        if (RTL_SCRIPTS.includes(part)) return true;
        if (LTR_SCRIPTS.includes(part)) return false;
    }
    return RTL_LANGUAGES.includes(language);
}

/**
 * A language's name in that language, as the browser knows it (`Français`
 * for `fr`); `null` when it doesn't, or can only name it in another language.
 */
export function ownName(tag: string): string | null {
    const normalized = normalizeTag(tag);
    if (!wellFormedTag(normalized)) return null;
    try {
        if (!Intl.DisplayNames.supportedLocalesOf([normalized]).length) return null;
        const name = new Intl.DisplayNames([normalized], { type: 'language', fallback: 'none' }).of(normalized);
        if (!name) return null;
        // Lists of languages name each with a capital, whatever its own sentences do.
        const [first = ''] = Array.from(name);
        return first.toLocaleUpperCase(normalized) + name.slice(first.length);
    } catch {
        return null;
    }
}

/** The name part of one of the site's own keys (`custom.<name>`): 1 to 193 letters, digits, `_`, `.` and `-`. */
export function isCustomName(name: string): boolean {
    return /^[A-Za-z0-9_.-]{1,193}$/.test(name);
}

function isArgumentName(name: string): boolean {
    return name.length <= 64 && /^[a-z_][a-z0-9_]*$/.test(name);
}

/**
 * The arguments a message names, written `{name}`; `{{` is a brace itself
 * and a lone `}` is only itself. `null` when a `{` neither is doubled nor
 * opens a well-formed `{name}`.
 */
export function placeholders(message: string): string[] | null {
    const names: string[] = [];
    let rest = message;
    for (;;) {
        const open = rest.indexOf('{');
        if (open < 0) return names;
        const after = rest.slice(open + 1);
        if (after.startsWith('{')) {
            rest = after.slice(1);
            continue;
        }
        const close = after.indexOf('}');
        if (close < 0) return null;
        const name = after.slice(0, close);
        if (!isArgumentName(name)) return null;
        names.push(name);
        rest = after.slice(close + 1);
    }
}

export type MessageIssue =
    /** A `{` that isn't `{name}` or `{{`. */
    | { kind: 'broken' }
    /** Arguments the message can't be given. */
    | { kind: 'unknown'; names: string[] };

/** What una-rs would refuse about a message's arguments, given those its key takes; `null` when nothing. */
export function messageIssue(message: string, takes: string[]): MessageIssue | null {
    const used = placeholders(message);
    if (used === null) return { kind: 'broken' };
    const unknown = [...new Set(used.filter((name) => !takes.includes(name)))];
    return unknown.length ? { kind: 'unknown', names: unknown } : null;
}

/** `text` with `insert` in place of what's selected between `start` and `end`, and where the caret goes after. */
export function insertAt(text: string, insert: string, start: number, end: number): { text: string; caret: number } {
    const from = Math.max(0, Math.min(start, text.length));
    const to = Math.max(from, Math.min(end, text.length));
    return { text: text.slice(0, from) + insert + text.slice(to), caret: from + insert.length };
}

/** What's wrong with a language's own name, by una-rs's rule: 1 to 60 characters once trimmed, none a control or an invisible formatting character. */
export function nameIssue(name: string): 'length' | 'characters' | null {
    const length = Array.from(name.trim()).length;
    if (length < 1 || length > 60) return 'length';
    return /[\p{Cc}\p{Cf}]/u.test(name.trim()) ? 'characters' : null;
}

/** The largest translator's file una-rs takes: its limit on a request's body. */
export const MAX_FILE_BYTES = 2 * 1024 * 1024;
/** The most messages one file may hold. */
export const MAX_FILE_ENTRIES = 5000;

export type FileIssue =
    | { kind: 'too_large'; bytes: number }
    | { kind: 'not_json' }
    | { kind: 'not_an_object' }
    /** A key whose value isn't text. */
    | { kind: 'not_text'; key: string }
    | { kind: 'empty' }
    | { kind: 'too_many'; count: number };

/** A file too large to send, by its size alone: said before it is read. */
export function sizeIssue(bytes: number): FileIssue | null {
    return bytes > MAX_FILE_BYTES ? { kind: 'too_large', bytes } : null;
}

/**
 * A translator's file as una-rs takes it: one object of key to message.
 * Every key is kept as it is written, `__proto__` too, for una-rs to judge:
 * the entries have no prototype for such a key to be mistaken for.
 */
export function readEntries(text: string): { entries: Record<string, string>; count: number } | { issue: FileIssue } {
    let parsed: unknown;
    try {
        parsed = JSON.parse(text);
    } catch {
        return { issue: { kind: 'not_json' } };
    }
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return { issue: { kind: 'not_an_object' } };
    const entries: Record<string, string> = Object.create(null);
    let count = 0;
    for (const [key, message] of Object.entries(parsed)) {
        if (typeof message !== 'string') return { issue: { kind: 'not_text', key } };
        entries[key] = message;
        count += 1;
    }
    if (count === 0) return { issue: { kind: 'empty' } };
    if (count > MAX_FILE_ENTRIES) return { issue: { kind: 'too_many', count } };
    return { entries, count };
}

/** One sentence for a file Studio won't send. */
export function fileIssueText(issue: FileIssue): string {
    switch (issue.kind) {
        case 'too_large':
            return `The file is ${(issue.bytes / (1024 * 1024)).toFixed(1)} MB, and one import takes 2 MB at most. Split it in two.`;
        case 'not_json':
            return 'That file isn’t JSON. Choose a file exported from here, or one of the same shape.';
        case 'not_an_object':
            return 'The file should be one object of key to message, such as {"page.home": "Home"}.';
        case 'not_text':
            return `The file should give each key its message as text; “${issue.key}” has something else.`;
        case 'empty':
            return 'The file has no messages.';
        case 'too_many':
            return `The file has ${issue.count.toLocaleString('en')} messages, and one import takes 5,000 at most. Split it in two.`;
    }
}

/** A refusal una-rs lists under a field: for an import, under the key of the entry it is about. */
export type Refusal = { field: string; code: string; message: string };

/** Codes una-rs gives the file as a whole or the language it is for, never one entry. */
const WHOLE_FILE_CODES = ['too_many', 'too_many_entries', 'unserved_locale', 'invalid_locale'];

/** An import's refusals apart: those about the file as a whole, and those about one entry each. */
export function splitRefusals(refusals: Refusal[]): { whole: Refusal[]; entries: Refusal[] } {
    const whole: Refusal[] = [];
    const entries: Refusal[] = [];
    for (const refusal of refusals) (WHOLE_FILE_CODES.includes(refusal.code) ? whole : entries).push(refusal);
    return { whole, entries };
}
