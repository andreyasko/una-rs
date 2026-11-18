/**
 * Fills a una-rs message's arguments in and chooses its plurals, as una-rs
 * itself does (`una_kernel::i18n`). The format is read by `una-rs-client`'s
 * `message.ts`, which Studio uses too; that file has no imports, so the
 * catalog code and tests both use this one. Import it from `./i18n`.
 */
import { formatMessage } from 'una-rs-client/src/message.ts';

/**
 * A message with its `{name}` arguments filled in. `{{` is a brace itself,
 * the one escape una-rs has outside a plural; a `}` alone or doubled is
 * only itself. An argument `args` doesn't have stays as written, and so
 * does a `{` that nothing closes.
 *
 * `{count, plural, one {# item} other {# items}}` takes the branch for the
 * number `count` is: `=N` for that number, else the one for its plural
 * category in `language`, else `other`. `language` is the language the
 * message is written in: `pluralLanguage(catalog, key)` for a message of
 * una-rs's catalog. Without it, and on a runtime without
 * `Intl.PluralRules` (Hermes today), only `=N` and `other` are chosen. In
 * a branch `#` is the number and `##` a `#` itself.
 */
export function format(message: string, args: Record<string, string | number> = {}, language?: string): string {
    return formatMessage(message, args, language);
}

/**
 * A message as it is shown when nothing fills it in: `{{` is a brace. A
 * message read straight from the catalog needs this as much as one with
 * arguments does; without it the escape itself is shown. A plural stays as
 * written, its own `{{` too: nothing chooses its branch.
 */
export function plain(message: string): string {
    return message.includes('{{') ? format(message) : message;
}

const plainCatalogs = new WeakMap<Record<string, string>, Record<string, string>>();

/**
 * A catalog for reading messages straight out of, each as `plain` gives it.
 * The same catalog gives the same object back, so nothing that depends on
 * it redraws, and a catalog without an escape in it is given back itself.
 * Not for `format`: a message it fills in is read from the catalog as
 * una-rs sent it.
 */
export function plainCatalog<T extends Record<string, string>>(messages: T): T {
    const made = plainCatalogs.get(messages);
    if (made) return made as T;
    let out: Record<string, string> | null = null;
    for (const [key, message] of Object.entries(messages)) {
        if (!message.includes('{{')) continue;
        out ??= { ...messages };
        out[key] = format(message);
    }
    const result = (out ?? messages) as T;
    plainCatalogs.set(messages, result);
    return result;
}
