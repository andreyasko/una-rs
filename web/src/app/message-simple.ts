/**
 * The part of the message format (`message.ts`) most messages need: text,
 * `{name}` arguments and `{{`. A message with a plural needs the whole
 * renderer, which loads when the first one is shown (`i18n.ts`), so the
 * first load carries only this. `null` means "not one of these": anything
 * that could be a plural's head, `{name,`, sends the message to the whole
 * renderer, which may read it as an argument after all. For every other
 * message the answer is the whole renderer's: `scripts/test-message.mjs`
 * runs both over the shared cases. It imports a type only, so Node runs it
 * as it is.
 */
import type { Args } from './message';

const PLURAL_HEAD = /\{\s*[a-z0-9_]*\s*,/;

export function formatSimple(message: string, args: Args = {}): string | null {
    if (!message.includes('{')) return message;
    if (PLURAL_HEAD.test(message)) return null;
    let out = '';
    let at = 0;
    for (;;) {
        const open = message.indexOf('{', at);
        if (open < 0) return out + message.slice(at);
        out += message.slice(at, open);
        if (message[open + 1] === '{') {
            out += '{';
            at = open + 2;
            continue;
        }
        const close = message.indexOf('}', open + 1);
        if (close < 0) return out + message.slice(open);
        const name = message.slice(open + 1, close);
        out += Object.prototype.hasOwnProperty.call(args, name) ? String(args[name]) : message.slice(open, close + 1);
        at = close + 1;
    }
}
