/**
 * What Studio checks about language tags and messages before una-rs does,
 * by una-rs's own rules (`una_kernel::i18n`), so a slip is pointed out while
 * it is typed. The server decides; nothing here is trusted by it.
 */

import { formatMessage, messageArguments, messagePlurals, pluralExamples, pluralNumbers, type PluralFlaw } from 'una-rs-client/src/message.ts';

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

/**
 * The arguments a message names: its `{name}`s, and of each plural
 * (`{count, plural, one {…} other {…}}`) the argument it follows and those
 * in its forms. `{{` is a brace itself and a lone `}` is only itself.
 * `null` when una-rs wouldn't take the message as written. Read by
 * una-rs-client's `message.ts`, as NEO reads messages.
 */
export function placeholders(message: string): string[] | null {
    const read = messageArguments(message);
    return 'names' in read ? read.names : null;
}

export type MessageIssue =
    /** A `{` that isn't `{name}`, a plural or `{{`. */
    | { kind: 'broken' }
    /** A plural that isn't written right. */
    | { kind: 'plural'; flaw: PluralFlaw }
    /** Arguments the message can't be given. */
    | { kind: 'unknown'; names: string[] };

/** What una-rs would refuse about a message's arguments and plurals, given the arguments its key takes; `null` when nothing. */
export function messageIssue(message: string, takes: string[]): MessageIssue | null {
    const read = messageArguments(message);
    if ('flaw' in read) return read.flaw.kind === 'plural' ? { kind: 'plural', flaw: read.flaw.flaw } : { kind: 'broken' };
    const unknown = [...new Set(read.names.filter((name) => !takes.includes(name)))];
    return unknown.length ? { kind: 'unknown', names: unknown } : null;
}

/** One sentence for a plural una-rs wouldn't take, saying what to change. */
export function pluralFlawText(flaw: PluralFlaw): string {
    switch (flaw.kind) {
        case 'keyword':
            return 'A plural is written {count, plural, one {…} other {…}}: the word plural, between commas, comes after the argument’s name.';
        case 'selector':
            return flaw.token === ''
                ? 'Name each form before its text: zero, one, two, few, many or other, or = and a number, as in =0.'
                : `“${flaw.token}” isn’t a form. The forms are zero, one, two, few, many and other, or = and a number, as in =0.`;
        case 'branch':
            return `Put the text of “${flaw.token}” in braces after it: ${flaw.token} {…}.`;
        case 'twice':
            return `The form “${flaw.token}” is there twice. Keep one.`;
        case 'missing_other':
            return 'A plural needs the form “other”. It is used for every number the other forms don’t take.';
        case 'too_many':
            return 'A plural has 12 forms at most.';
        case 'nested':
            return 'A form’s text can’t hold another plural. Write the words for both in each form.';
        case 'placeholder':
            return 'In a form’s text, write an argument as {name}, and a brace itself as {{.';
        case 'unclosed':
            return 'The plural isn’t closed. Each form’s text ends with }, and so does the plural.';
        case 'stray':
            return 'A form’s text can’t have a } in it. After a form’s text comes the next form, or the } that closes the plural.';
        case 'trailing':
            return 'There is a } on its own after the plural. A form’s text can’t have a } in it: it ends at the first one.';
        case 'padded':
            return `Write =${flaw.token.slice(1).replace(/^0+(?=[0-9])/, '')}, not ${flaw.token}.`;
    }
}

/**
 * A plural to start from for an argument, with the forms the language's
 * plurals have, as una-rs lists them for it (`plural_forms`):
 * `{count, plural, one {#} few {#} many {#} other {#}}` for Russian. The
 * server's list, since it is the server that words emails and pushes; a
 * browser's rules differ from it for some languages.
 */
export function pluralTemplate(name: string, forms: readonly string[]): string {
    const written = forms.includes('other') ? forms : [...forms, 'other'];
    return `{${name}, plural, ${written.map((form) => `${form} {#}`).join(' ')}}`;
}

/** The arguments a message chooses a plural by, each once: those a translation is offered a plural for. */
export function pluralArguments(message: string | null | undefined): string[] {
    return message ? [...new Set(messagePlurals(message).map((plural) => plural.name))] : [];
}

/**
 * For each plural of a message, in order, the forms the language uses
 * (`forms`, una-rs's list for it) that the plural lacks; plurals that lack
 * none are left out. Such a plural is stored all the same: the numbers
 * take its `other` form. A form isn't lacking when the plural names every
 * number of it instead: `=0 {…} =1 {…} other {…}` is whole in French,
 * whose `one` is 0 and 1. Which numbers a form has is the browser's word,
 * among 0 to 200 and a million; where it knows none for a form, the form
 * counts as lacking.
 */
export function missingForms(message: string, forms: readonly string[], language: string): { name: string; forms: string[] }[] {
    const plurals = messagePlurals(message);
    if (plurals.length === 0) return [];
    const numbers = pluralNumbers(language);
    return plurals
        .map((plural) => {
            const exact = new Set(plural.branches.map((b) => b.exact));
            const lacking = forms.filter((form) => {
                if (form === 'other' || plural.branches.some((b) => b.category === form)) return false;
                const of = numbers.find((n) => n.category === form)?.numbers ?? [];
                return of.length === 0 || !of.every((n) => exact.has(n));
            });
            return { name: plural.name, forms: lacking };
        })
        .filter((lacking) => lacking.forms.length > 0);
}

/** The most numbers a preview shows. */
const MAX_SAMPLES = 8;

/**
 * A message's plurals as a browser words them for some numbers: 0, one
 * number for each form the language uses, then a second where it isn't
 * the next (21 for Russian's `one`) and the numbers the message names
 * itself (`=0`), up to eight in all, so that every form is shown before
 * any is shown twice. Each plural is shown in its line of the message,
 * every plural given the same number and other arguments left as `{name}`.
 * `null` for a message without a plural.
 *
 * Rendered by the code NEO shows messages with, by the browser's plural
 * rules. una-rs words emails and pushes by its own, which differ from a
 * browser's for some languages.
 */
export function pluralPreview(message: string, language: string): { number: number; text: string }[] | null {
    const plurals = messagePlurals(message);
    if (plurals.length === 0) return null;
    // The lines plurals are in, each once: a long message is not repeated whole for every number.
    const lines: string[] = [];
    let shownTo = -1;
    for (const plural of plurals) {
        if (plural.start < shownTo) continue;
        const from = message.lastIndexOf('\n', plural.start) + 1;
        const end = message.indexOf('\n', plural.start + plural.raw.length);
        shownTo = end < 0 ? message.length : end;
        lines.push(message.slice(from, shownTo).trim());
    }
    const examples = pluralExamples(language);
    const wanted = [
        0,
        ...examples.flatMap((form) => form.numbers.slice(0, 1)),
        ...examples.flatMap((form) => form.numbers.slice(1)),
        ...plurals.flatMap((plural) => plural.branches.flatMap((branch) => (branch.exact === null ? [] : [branch.exact]))),
    ];
    const numbers = [...new Set(wanted)].slice(0, MAX_SAMPLES).sort((a, b) => a - b);
    const names = [...new Set(plurals.map((plural) => plural.name))];
    return numbers.map((number) => {
        const args = Object.fromEntries(names.map((name) => [name, number]));
        return { number, text: lines.map((line) => formatMessage(line, args, language)).join(' … ') };
    });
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
