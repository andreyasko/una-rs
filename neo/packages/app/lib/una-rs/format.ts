/**
 * Fills a una-rs message's `{name}` arguments in, as una-rs itself does
 * (`interpolate` in `una_kernel::i18n`). It has no imports, so the catalog
 * code and tests both use it; import it from `./i18n`.
 */

/**
 * A message with its `{name}` arguments filled in. `{{` is a brace itself,
 * the one escape una-rs has; a `}` alone or doubled is only itself. An
 * argument `args` doesn't have stays as written, and so does a `{` that
 * nothing closes.
 */
export function format(message: string, args: Record<string, string | number> = {}): string {
    let out = '';
    let rest = message;
    for (;;) {
        const open = rest.indexOf('{');
        if (open < 0) return out + rest;
        out += rest.slice(0, open);
        const after = rest.slice(open + 1);
        if (after.startsWith('{')) {
            out += '{';
            rest = after.slice(1);
            continue;
        }
        const close = after.indexOf('}');
        if (close < 0) return out + rest.slice(open);
        const name = after.slice(0, close);
        out += Object.prototype.hasOwnProperty.call(args, name) ? String(args[name]) : `{${name}}`;
        rest = after.slice(close + 1);
    }
}

/**
 * A message as it is shown when nothing fills it in: `{{` is a brace. A
 * message read straight from the catalog needs this as much as one with
 * arguments does; without it the escape itself is shown.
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
