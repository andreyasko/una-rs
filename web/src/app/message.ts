/**
 * una-rs's message format, rendered as una-rs renders it
 * (`crates/una-kernel/src/i18n/message.rs`). This is the rendering half of
 * `neo/packages/una-rs-client/src/message.ts`, copied rather than imported:
 * `neo/` isn't in the image builds' context, and the app shares no code with
 * it. `scripts/test-message.mjs` runs it over the cases both of those pass
 * (`neo/packages/una-rs-client/test/message-cases.json`), so the copy can't
 * drift without a check failing. It has no imports, so Node runs it as it is.
 *
 * A message is text with arguments, `{name}`, and plurals,
 * `{name, plural, one {# item} other {# items}}`; `{{` is a brace itself,
 * and `#` in a branch the number as it was given (`##` a `#`). A branch is
 * `=N` for the number, else its plural category in the language the message
 * is written in, else `other`. What isn't a well-formed plural reads as an
 * argument; an argument without a value stays as written.
 */

type Category = 'zero' | 'one' | 'two' | 'few' | 'many' | 'other';
type Branch = { exact: number | null; category: Category | null; text: string };
type Plural = { name: string; raw: string; branches: Branch[] };

const CATEGORIES: readonly string[] = ['zero', 'one', 'two', 'few', 'many', 'other'];
const MAX_BRANCHES = 12;
const NAME = /^[a-z_][a-z0-9_]*$/;
const NAME_CHAR = /[a-z0-9_]/;
const EXACT = /^=[0-9]{1,9}$/;
const NUMBER = /^[0-9]{1,18}$/;

const isName = (name: string) => name.length <= 64 && NAME.test(name);
const isSpace = (c: string | undefined) => c === ' ' || c === '\t' || c === '\n' || c === '\r';
function skip(text: string, at: number): number {
    while (isSpace(text[at])) at += 1;
    return at;
}

/** The name and comma of a plural's head, `text[open]` being `{`. */
function head(text: string, open: number): { name: string; comma: number } | null {
    const start = skip(text, open + 1);
    let at = start;
    while (at < text.length && NAME_CHAR.test(text[at]!)) at += 1;
    const name = text.slice(start, at);
    const comma = skip(text, at);
    return isName(name) && text[comma] === ',' ? { name, comma } : null;
}

/** Where a branch whose text starts at `from` ends (its `}`), or -1 when it isn't one. */
function branchEnd(text: string, from: number): number {
    let at = from;
    for (;;) {
        const c = text[at];
        if (c === undefined) return -1;
        if (c === '}') return at;
        if (c !== '{') at += 1;
        else if (text[at + 1] === '{') at += 2;
        else {
            let end = at + 1;
            while (end < text.length && NAME_CHAR.test(text[end]!)) end += 1;
            if (text[end] === '}' && isName(text.slice(at + 1, end))) at = end + 1;
            else return -1;
        }
    }
}

/** The well-formed plural at `text[open]`, with where it ends; null when there is none. */
function readPlural(text: string, open: number): { plural: Plural; end: number } | null {
    const h = head(text, open);
    if (!h) return null;
    let at = skip(text, h.comma + 1);
    if (!text.startsWith('plural', at)) return null;
    at = skip(text, at + 6);
    if (text[at] !== ',') return null;
    at += 1;
    const branches: Branch[] = [];
    for (;;) {
        at = skip(text, at);
        if (at >= text.length) return null;
        if (text[at] === '}') break;
        const start = at;
        while (at < text.length && !isSpace(text[at]) && text[at] !== '{' && text[at] !== '}') at += 1;
        const token = text.slice(start, at);
        at = skip(text, at);
        const exact = EXACT.test(token) ? Number(token.slice(1)) : null;
        const category = CATEGORIES.includes(token) ? (token as Category) : null;
        if (exact === null && category === null) return null;
        if (text[at] !== '{') return null;
        if (branches.some((b) => b.exact === exact && b.category === category)) return null;
        if (branches.length === MAX_BRANCHES) return null;
        const close = branchEnd(text, at + 1);
        if (close < 0) return null;
        branches.push({ exact, category, text: text.slice(at + 1, close) });
        at = close + 1;
    }
    if (!branches.some((b) => b.category === 'other')) return null;
    return { plural: { name: h.name, raw: text.slice(open, at + 1), branches }, end: at + 1 };
}

const rules = new Map<string, Intl.PluralRules | null>();

/** The cardinal rules of a language or its base language; null (every number `other`) when the runtime knows neither. */
function pluralRules(language: string): Intl.PluralRules | null {
    const tag = language.trim().replace(/_/g, '-').toLowerCase();
    const kept = rules.get(tag);
    if (kept !== undefined) return kept;
    let made: Intl.PluralRules | null = null;
    for (const candidate of [tag, tag.split('-')[0] ?? '']) {
        try {
            if (candidate && Intl.PluralRules.supportedLocalesOf([candidate]).length > 0) {
                made = new Intl.PluralRules(candidate);
                break;
            }
        } catch {
            // Not a tag: the next, or none.
        }
    }
    if (rules.size >= 256) rules.clear();
    rules.set(tag, made);
    return made;
}

function category(language: string, digits: string): Category {
    const made = pluralRules(language);
    if (!made || !NUMBER.test(digits)) return 'other';
    // Past 15 digits a number isn't exact, and only the last six decide.
    const written = digits.replace(/^0+(?=[0-9])/, '');
    const n = written.length > 15 ? 1_000_000 + Number(written.slice(-6)) : Number(written);
    const c = made.select(n);
    return CATEGORIES.includes(c) ? (c as Category) : 'other';
}

function choose(plural: Plural, value: string, language: string | undefined): string {
    let chosen: Branch | undefined;
    if (NUMBER.test(value)) {
        const digits = value.replace(/^0+(?=[0-9])/, '');
        chosen = plural.branches.find((b) => b.exact !== null && String(b.exact) === digits);
        if (!chosen && language !== undefined) {
            const c = category(language, value);
            chosen = plural.branches.find((b) => b.category === c);
        }
    }
    chosen ??= plural.branches.find((b) => b.category === 'other');
    return chosen ? chosen.text : '';
}

/** A branch's text with `#`, `##`, `{{` and its arguments filled in. */
function branch(text: string, value: string, arg: (name: string) => string | undefined): string {
    let out = '';
    let at = 0;
    while (at < text.length) {
        let next = at;
        while (next < text.length && text[next] !== '{' && text[next] !== '#') next += 1;
        out += text.slice(at, next);
        if (next >= text.length) break;
        if (text[next] === '#') {
            const doubled = text[next + 1] === '#';
            out += doubled ? '#' : value;
            at = next + (doubled ? 2 : 1);
        } else if (text[next + 1] === '{') {
            out += '{';
            at = next + 2;
        } else {
            const close = text.indexOf('}', next);
            if (close < 0) {
                out += text.slice(next);
                break;
            }
            const name = text.slice(next + 1, close);
            out += arg(name) ?? `{${name}}`;
            at = close + 1;
        }
    }
    return out;
}

export type Args = Record<string, string | number>;

/**
 * `message` with `args` filled in. `language` is the language the message is
 * written in, whose rules choose a plural's branch: for a catalog message,
 * `plurals[key]` where the catalog has one, else its `locale`.
 */
export function formatMessage(message: string, args: Args = {}, language?: string): string {
    if (!message.includes('{')) return message;
    const arg = (name: string) => (Object.prototype.hasOwnProperty.call(args, name) ? String(args[name]) : undefined);
    let out = '';
    let at = 0;
    while (at < message.length) {
        const open = message.indexOf('{', at);
        if (open < 0) {
            out += message.slice(at);
            break;
        }
        out += message.slice(at, open);
        if (message[open + 1] === '{') {
            out += '{';
            at = open + 2;
            continue;
        }
        const read = readPlural(message, open);
        if (read) {
            const value = arg(read.plural.name);
            out += value === undefined ? read.plural.raw : branch(choose(read.plural, value, language), value, arg);
            at = read.end;
            continue;
        }
        const close = message.indexOf('}', open + 1);
        if (close < 0) {
            out += message.slice(open);
            break;
        }
        out += arg(message.slice(open + 1, close)) ?? message.slice(open, close + 1);
        at = close + 1;
    }
    return out;
}
