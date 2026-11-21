/**
 * A message's plural, read as una-rs reads it (crates/una-kernel/src/i18n/
 * message.rs): `{name, plural, <selector> {text} …}`, where `{{` is a
 * literal `{`, a selector is `=N` or a category, and a branch's text holds
 * arguments (`{name}`) and `#` but no `}` or other plural. Languages'
 * screen (languages.tsx) uses it to say which forms a message lacks and to
 * write the forms a language has into a message, leaving the rest of it
 * as it is. Kept apart from the screen so scripts/test-studio.mjs runs it.
 */

export type Plural = {
    /** The argument the plural counts. */
    arg: string;
    /** Where it starts (its `{`) and ends (after its `}`) in the message. */
    start: number;
    end: number;
    branches: { selector: string; text: string }[];
};

const HEAD = /^\{\s*([a-z_][a-z0-9_]*)\s*,\s*plural\s*,/;
const SELECTOR = /^\s*(=\d{1,9}|zero|one|two|few|many|other)\s*\{/;

/** The first well-formed plural of `message`, or null when it has none. */
export function findPlural(message: string): Plural | null {
    for (let i = 0; i < message.length; i++) {
        if (message.startsWith('{{', i)) {
            i++;
            continue;
        }
        if (message[i] !== '{') continue;
        const head = HEAD.exec(message.slice(i));
        if (!head) continue;
        let j = i + head[0].length;
        const branches: Plural['branches'] = [];
        for (;;) {
            const sel = SELECTOR.exec(message.slice(j));
            if (!sel) break;
            let k = j + sel[0].length;
            let text = '';
            let closed = false;
            while (k < message.length) {
                if (message.startsWith('{{', k)) {
                    text += '{{';
                    k += 2;
                } else if (message[k] === '{') {
                    // An argument: up to its `}`.
                    const close = message.indexOf('}', k);
                    if (close < 0) break;
                    text += message.slice(k, close + 1);
                    k = close + 1;
                } else if (message[k] === '}') {
                    closed = true;
                    k++;
                    break;
                } else {
                    text += message[k];
                    k++;
                }
            }
            if (!closed) break;
            branches.push({ selector: sel[1], text });
            j = k;
        }
        const tail = /^\s*\}/.exec(message.slice(j));
        if (tail && branches.length > 0) return { arg: head[1], start: i, end: j + tail[0].length, branches };
    }
    return null;
}

/**
 * `message` with its plural written in the forms `forms` (a language's):
 * the branches it has for those forms and its exact numbers (`=0`) are
 * kept, a form it lacks starts as `…`, and a form the language doesn't
 * have goes; the text around the plural is left as it is. Null when the
 * message has no plural.
 */
export function pluralTemplate(message: string, forms: string[]): string | null {
    const p = findPlural(message);
    if (!p) return null;
    const exact = p.branches.filter((b) => b.selector.startsWith('='));
    const named = new Map(p.branches.filter((b) => !b.selector.startsWith('=')).map((b) => [b.selector, b.text]));
    const branches = [...exact.map((b) => `${b.selector} {${b.text}}`), ...forms.map((f) => `${f} {${named.get(f) ?? '…'}}`)];
    return `${message.slice(0, p.start)}{${p.arg}, plural, ${branches.join(' ')}}${message.slice(p.end)}`;
}

/** The forms of `forms` a message's plural lacks; empty when it has no plural. */
export function missingForms(message: string, forms: string[]): string[] {
    const p = findPlural(message);
    if (!p) return [];
    const has = new Set(p.branches.map((b) => b.selector));
    return forms.filter((f) => !has.has(f));
}
