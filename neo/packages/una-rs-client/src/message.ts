/**
 * una-rs's message format, read as una-rs reads it (`message.rs` of
 * `una_kernel::i18n`): the same text and values give the same result there
 * and here, and a change there is a change here. NEO fills messages in with
 * this and Studio checks and previews them with it. It has no imports.
 *
 * A message is text with arguments, `{name}`, and plurals:
 *
 *     {name, plural, <selector> {text} <selector> {text} ...}
 *
 * - `{{` is a brace itself, the only escape outside a plural. A `}` alone
 *   is itself, and so is `#`.
 * - Spaces, tabs and line breaks are free around the name, the commas, the
 *   word `plural`, the selectors and between branches.
 * - A selector is `=N` (1 to 9 digits, compared as a number) or one of
 *   `zero one two few many other`. `other` is required, none comes twice,
 *   and there are 12 at most.
 * - A branch's text holds arguments and `{{` as elsewhere; `#` is the
 *   number as its value was given and `##` a `#` itself. It can't hold a
 *   `}` or another plural.
 * - A message isn't stored with a `}` after a plural that no `{{` since the
 *   plural pairs with: it is one meant for a branch's text, which ended at
 *   the `}` before it.
 *
 * The number is the argument's value when that is 1 to 18 digits. The
 * branch is `=N` for that number, else the one named by the number's plural
 * category in the language the message is written in, else `other`; any
 * other value takes `other`. An argument without a value leaves its
 * `{name}`, or its whole plural, as written. What isn't a well-formed
 * plural reads as it did before there were plurals: `{`, whatever is up to
 * the next `}`, as an argument's name.
 *
 * `test/message-cases.json` holds the cases both sides pass.
 */

export type PluralCategory = 'zero' | 'one' | 'two' | 'few' | 'many' | 'other';

/** The categories in the order they are listed everywhere. */
export const PLURAL_CATEGORIES: readonly PluralCategory[] = ['zero', 'one', 'two', 'few', 'many', 'other'];

/** The most branches one plural may have. */
export const MAX_PLURAL_BRANCHES = 12;

/** What is wrong with something that starts as a plural does; una-rs refuses it as `invalid_plural`. */
export type PluralFlaw =
    /** After the name and its comma comes something other than `plural` and a comma. */
    | { kind: 'keyword' }
    /** Where a selector is expected stands `token`, which isn't one. */
    | { kind: 'selector'; token: string }
    /** The selector `token` isn't followed by its text in braces. */
    | { kind: 'branch'; token: string }
    /** The selector `token` is there twice. */
    | { kind: 'twice'; token: string }
    | { kind: 'missing_other' }
    | { kind: 'too_many' }
    /** A branch holds another plural. */
    | { kind: 'nested' }
    /** A branch has a `{` that neither is doubled nor opens `{name}`. */
    | { kind: 'placeholder' }
    /** The text ends inside the plural. */
    | { kind: 'unclosed' }
    /** After a branch comes neither a selector nor the closing brace: the branch had a `}` in its text. */
    | { kind: 'stray' }
    /** `=N` written with leading zeros. */
    | { kind: 'padded'; token: string }
    /** After the plural stands a `}` that no `{{` since it pairs with: a branch's text had a `}` that closed it early. */
    | { kind: 'trailing' };

/** Why una-rs wouldn't store a message as written. */
export type MessageFlaw =
    /** A `{` that neither is doubled nor opens `{name}` or a plural (`invalid_placeholder`). */
    | { kind: 'placeholder' }
    | { kind: 'plural'; flaw: PluralFlaw };

/** One branch of a plural. */
export type PluralBranch = {
    /** The selector as written: `one`, `=0`. */
    selector: string;
    /** The number of `=N`; `null` for a category. */
    exact: number | null;
    category: PluralCategory | null;
    text: string;
};

/** A well-formed plural of a message. */
export type MessagePlural = {
    /** The argument whose value chooses the branch. */
    name: string;
    /** All of it as written, from `{` to `}`. */
    raw: string;
    /** Where in the message it starts. */
    start: number;
    branches: PluralBranch[];
};

const NAME = /^[a-z_][a-z0-9_]*$/;
const NAME_CHAR = /[a-z0-9_]/;
const EXACT = /^=[0-9]{1,9}$/;
const NUMBER = /^[0-9]{1,18}$/;

function isArgumentName(name: string): boolean {
    return name.length <= 64 && NAME.test(name);
}

function isSpace(char: string | undefined): boolean {
    return char === ' ' || char === '\t' || char === '\n' || char === '\r';
}

function skipSpaces(text: string, at: number): number {
    while (isSpace(text[at])) at += 1;
    return at;
}

function isCategory(token: string): token is PluralCategory {
    return (PLURAL_CATEGORIES as readonly string[]).includes(token);
}

/** Where the comma of a plural's head is, `text[open]` being `{`: the brace, a name and a comma. */
function pluralHead(text: string, open: number): { name: string; comma: number } | null {
    const start = skipSpaces(text, open + 1);
    let at = start;
    while (at < text.length && NAME_CHAR.test(text[at]!)) at += 1;
    const name = text.slice(start, at);
    const comma = skipSpaces(text, at);
    return isArgumentName(name) && text[comma] === ',' ? { name, comma } : null;
}

type Read = { plural: MessagePlural; padded: string | null; end: number } | { flaw: PluralFlaw };

/** Where the branch whose text starts at `from` ends: at its `}`. */
function branchEnd(text: string, from: number): number | PluralFlaw {
    let at = from;
    for (;;) {
        const char = text[at];
        if (char === undefined) return { kind: 'unclosed' };
        if (char === '}') return at;
        if (char !== '{') {
            at += 1;
        } else if (text[at + 1] === '{') {
            at += 2;
        } else {
            let end = at + 1;
            while (end < text.length && NAME_CHAR.test(text[end]!)) end += 1;
            if (text[end] === '}' && isArgumentName(text.slice(at + 1, end))) at = end + 1;
            else return { kind: pluralHead(text, at) ? 'nested' : 'placeholder' };
        }
    }
}

/** The plural at `text[open]`, a `{`: `null` when it doesn't start as one, and what is wrong with it when it isn't one. */
function readPlural(text: string, open: number): Read | null {
    const head = pluralHead(text, open);
    if (!head) return null;
    let at = skipSpaces(text, head.comma + 1);
    if (!text.startsWith('plural', at)) return { flaw: { kind: 'keyword' } };
    at = skipSpaces(text, at + 'plural'.length);
    if (text[at] !== ',') return { flaw: { kind: 'keyword' } };
    at += 1;
    const branches: PluralBranch[] = [];
    let padded: string | null = null;
    for (;;) {
        at = skipSpaces(text, at);
        if (at >= text.length) return { flaw: { kind: 'unclosed' } };
        if (text[at] === '}') break;
        // What stands where a selector should: up to a space or a brace.
        const start = at;
        while (at < text.length && !isSpace(text[at]) && text[at] !== '{' && text[at] !== '}') at += 1;
        const token = text.slice(start, at);
        at = skipSpaces(text, at);
        const opens = text[at] === '{';
        const exact = EXACT.test(token) ? Number(token.slice(1)) : null;
        const category = isCategory(token) ? token : null;
        if (exact === null && category === null) {
            return { flaw: branches.length > 0 && !opens ? { kind: 'stray' } : { kind: 'selector', token } };
        }
        if (!opens) return { flaw: { kind: 'branch', token } };
        if (branches.some((b) => b.exact === exact && b.category === category)) return { flaw: { kind: 'twice', token } };
        if (branches.length === MAX_PLURAL_BRANCHES) return { flaw: { kind: 'too_many' } };
        const close = branchEnd(text, at + 1);
        if (typeof close !== 'number') return { flaw: close };
        branches.push({ selector: token, exact, category, text: text.slice(at + 1, close) });
        if (exact !== null && token.length > 2 && token[1] === '0') padded ??= token;
        at = close + 1;
    }
    if (!branches.some((b) => b.category === 'other')) return { flaw: { kind: 'missing_other' } };
    return { plural: { name: head.name, raw: text.slice(open, at + 1), start: open, branches }, padded, end: at + 1 };
}

type Piece =
    | { kind: 'text'; text: string }
    /** `{{`. */
    | { kind: 'brace' }
    /** `{…}`: `name` is what the braces hold, whatever it is. */
    | { kind: 'argument'; name: string; raw: string; flaw: PluralFlaw | null }
    | { kind: 'plural'; plural: MessagePlural; padded: string | null }
    /** A `{` nothing closes, with the rest of the message. */
    | { kind: 'open'; raw: string; flaw: PluralFlaw | null };

/** A message's pieces in order; every character is in exactly one. */
function pieces(message: string): Piece[] {
    const found: Piece[] = [];
    let at = 0;
    while (at < message.length) {
        const open = message.indexOf('{', at);
        if (open < 0) {
            found.push({ kind: 'text', text: message.slice(at) });
            break;
        }
        if (open > at) found.push({ kind: 'text', text: message.slice(at, open) });
        if (message[open + 1] === '{') {
            found.push({ kind: 'brace' });
            at = open + 2;
            continue;
        }
        const read = readPlural(message, open);
        if (read && 'plural' in read) {
            found.push({ kind: 'plural', plural: read.plural, padded: read.padded });
            at = read.end;
            continue;
        }
        const flaw = read ? read.flaw : null;
        const close = message.indexOf('}', open + 1);
        if (close < 0) {
            found.push({ kind: 'open', raw: message.slice(open), flaw });
            break;
        }
        found.push({ kind: 'argument', name: message.slice(open + 1, close), raw: message.slice(open, close + 1), flaw });
        at = close + 1;
    }
    return found;
}

type BranchPiece = { kind: 'text'; text: string } | { kind: 'brace' } | { kind: 'hash' } | { kind: 'number' } | { kind: 'argument'; name: string };

/** The pieces of a branch's text, which `readPlural` has read already. */
function branchPieces(text: string): BranchPiece[] {
    const found: BranchPiece[] = [];
    let at = 0;
    while (at < text.length) {
        let next = at;
        while (next < text.length && text[next] !== '{' && text[next] !== '#') next += 1;
        if (next > at) found.push({ kind: 'text', text: text.slice(at, next) });
        if (next >= text.length) break;
        if (text[next] === '#') {
            const doubled = text[next + 1] === '#';
            found.push({ kind: doubled ? 'hash' : 'number' });
            at = next + (doubled ? 2 : 1);
        } else if (text[next + 1] === '{') {
            found.push({ kind: 'brace' });
            at = next + 2;
        } else {
            const close = text.indexOf('}', next);
            if (close < 0) {
                // Not in a branch `readPlural` read; the text as it is.
                found.push({ kind: 'text', text: text.slice(next) });
                break;
            }
            found.push({ kind: 'argument', name: text.slice(next + 1, close) });
            at = close + 1;
        }
    }
    return found;
}

function pluralArguments(plural: MessagePlural, names: string[]) {
    names.push(plural.name);
    for (const branch of plural.branches) {
        for (const piece of branchPieces(branch.text)) if (piece.kind === 'argument') names.push(piece.name);
    }
}

/**
 * The arguments a message names, read as una-rs reads a message before it
 * stores it: its `{name}`s, and of each plural the argument it chooses by
 * and those in its branches. Or why it wouldn't be stored.
 */
export function messageArguments(message: string): { names: string[] } | { flaw: MessageFlaw } {
    const names: string[] = [];
    // Since the last plural, how many `{{` no `}` has followed yet; `null` before any.
    let unpaired: number | null = null;
    for (const piece of pieces(message)) {
        if (piece.kind === 'text') {
            if (unpaired === null) continue;
            // `{n, plural, other {a {{b}} c}}` reads as a plural whose branch is `a {{b`, and ` c}}` after it:
            // more `}` than the `{{` they could go with.
            const closes = piece.text.split('}').length - 1;
            if (closes > unpaired) return { flaw: { kind: 'plural', flaw: { kind: 'trailing' } } };
            unpaired -= closes;
        } else if (piece.kind === 'brace') {
            if (unpaired !== null) unpaired += 1;
        } else if (piece.kind === 'argument' && isArgumentName(piece.name)) {
            names.push(piece.name);
        } else if (piece.kind === 'argument' || piece.kind === 'open') {
            return { flaw: piece.flaw ? { kind: 'plural', flaw: piece.flaw } : { kind: 'placeholder' } };
        } else if (piece.kind === 'plural') {
            if (piece.padded) return { flaw: { kind: 'plural', flaw: { kind: 'padded', token: piece.padded } } };
            pluralArguments(piece.plural, names);
            unpaired = 0;
        }
    }
    return { names };
}

/** The well-formed plurals of a message, in order. */
export function messagePlurals(message: string): MessagePlural[] {
    // Nothing without the word is one; most messages are told so here.
    if (!message.includes('plural')) return [];
    const found: MessagePlural[] = [];
    for (const piece of pieces(message)) if (piece.kind === 'plural') found.push(piece.plural);
    return found;
}

/** The most languages whose rules are kept. */
const MAX_RULES_KEPT = 256;
const rules = new Map<string, Intl.PluralRules | null>();

/**
 * The cardinal rules of a language, by its tag or else its base language's
 * (`pt-br` as `pt`); `null` when the runtime knows neither, where every
 * number is `other`. Never the rules of the runtime's own language, which
 * `Intl` would use for a tag it doesn't know.
 */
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
            // Not a tag, or a runtime without plural rules: the next, or none.
        }
    }
    // Tags come from the site's languages: few, but nothing is kept forever.
    if (rules.size >= MAX_RULES_KEPT) rules.clear();
    rules.set(tag, made);
    return made;
}

/**
 * The plural category of a whole number, given as 1 to 18 digits, in a
 * language; `other` for a language without rules.
 */
export function pluralCategory(language: string, digits: string): PluralCategory {
    const made = pluralRules(language);
    if (!made || !NUMBER.test(digits)) return 'other';
    // A number can't hold 16 digits or more exactly, and the last ones
    // decide. No language's rules look past a number's last six digits,
    // but for whether it is one of a few small numbers, which such a
    // number is not: a million and those six digits has its category.
    const written = digits.replace(/^0+(?=[0-9])/, '');
    const n = written.length > 15 ? 1_000_000 + Number(written.slice(-6)) : Number(written);
    const category = made.select(n);
    return isCategory(category) ? category : 'other';
}

/**
 * The categories a language's whole numbers have, in order, each with the
 * numbers that have it among 0 to 200 and a million, where every language's
 * rules for whole numbers show. `[{ category: 'other', … }]` with all of
 * them for a language without rules.
 */
export function pluralNumbers(language: string): { category: PluralCategory; numbers: number[] }[] {
    const numbers = new Map<PluralCategory, number[]>();
    for (const n of [...Array.from({ length: 201 }, (_, i) => i), 1_000_000]) {
        const category = pluralCategory(language, String(n));
        const of = numbers.get(category) ?? [];
        numbers.set(category, of);
        of.push(n);
    }
    return PLURAL_CATEGORIES.filter((category) => numbers.has(category)).map((category) => ({ category, numbers: numbers.get(category)! }));
}

/**
 * `pluralNumbers` with only the numbers to show each category by: the
 * smallest above 0, and the next one when that isn't the number after it
 * (21 for Russian's `one`). A category of 0 alone has 0.
 */
export function pluralExamples(language: string): { category: PluralCategory; numbers: number[] }[] {
    return pluralNumbers(language).map(({ category, numbers }) => {
        const [first, second] = numbers.filter((n) => n > 0);
        if (first === undefined) return { category, numbers: numbers.slice(0, 1) };
        return { category, numbers: second !== undefined && second !== first + 1 ? [first, second] : [first] };
    });
}

/** The text of the branch `value` takes. */
function choose(plural: MessagePlural, value: string, language: string | undefined): string {
    let chosen: PluralBranch | undefined;
    if (NUMBER.test(value)) {
        // Compared as numbers: `007` is 7.
        const digits = value.replace(/^0+(?=[0-9])/, '');
        chosen = plural.branches.find((b) => b.exact !== null && String(b.exact) === digits);
        if (!chosen && language !== undefined) {
            const category = pluralCategory(language, value);
            chosen = plural.branches.find((b) => b.category === category);
        }
    }
    chosen ??= plural.branches.find((b) => b.category === 'other');
    return chosen ? chosen.text : '';
}

/**
 * A message with its arguments filled in and its plurals chosen.
 *
 * `language` is the language the message is written in, whose rules choose
 * a plural's branch: for a message from una-rs's catalog, `plurals[key]`
 * where the catalog has one, else the catalog's `locale`. Without it a
 * plural takes its `=N` branch or `other`.
 *
 * An argument `args` doesn't have stays as written, and so do a plural
 * whose argument it doesn't have and a `{` that nothing closes.
 */
export function formatMessage(message: string, args: Record<string, string | number> = {}, language?: string): string {
    if (!message.includes('{')) return message;
    const has = (name: string) => Object.prototype.hasOwnProperty.call(args, name);
    let out = '';
    for (const piece of pieces(message)) {
        if (piece.kind === 'text') {
            out += piece.text;
        } else if (piece.kind === 'brace') {
            out += '{';
        } else if (piece.kind === 'argument') {
            out += has(piece.name) ? String(args[piece.name]) : piece.raw;
        } else if (piece.kind === 'open') {
            out += piece.raw;
        } else if (!has(piece.plural.name)) {
            out += piece.plural.raw;
        } else {
            const value = String(args[piece.plural.name]);
            for (const part of branchPieces(choose(piece.plural, value, language))) {
                if (part.kind === 'text') out += part.text;
                else if (part.kind === 'brace') out += '{';
                else if (part.kind === 'hash') out += '#';
                else if (part.kind === 'number') out += value;
                else out += has(part.name) ? String(args[part.name]) : `{${part.name}}`;
            }
        }
    }
    return out;
}
