/**
 * Numbers as people type them: a decimal comma (`1,5`) as well as a point,
 * spaces between thousands (`10 000`), nothing else. What doesn't read as
 * a number is a field error (the key of its words), never NaN: NaN would go
 * out as JSON `null`, which una-rs reads as "no limit".
 *
 * A whole-number field takes no point or comma at all: a whole number has no
 * fraction to write, so `1.000`, `10.000`, `1,0000` or `01,000` there is a
 * thousand (or a typo) written with a separator, never 1 or 10, and the
 * field asks for a whole number with no point or comma.
 *
 * In a decimal field a point or a comma before groups of three digits
 * (`1,000`, `10.000`, `1.000,5`, `1,000.5`) is refused as ambiguous rather
 * than read: English writes `1,000` for a thousand and Russian for one, and
 * German, Spanish, Italian, Turkish and Brazilian Portuguese (and some
 * Russian) write `1.000` for a thousand. Guessing wrong sends 1 for 1000
 * with a "Saved" to show for it, so the field asks for `1000` or `1.5`.
 * `0.500`, `0,500`, `1.25` and `1,2345` still read as fractions: no
 * thousands are written that way. None of this depends on the viewer's
 * language, so an admin who reads Studio in one language and types numbers
 * the other way gets the same answer.
 */

export type Parsed = { value: number; error?: undefined } | { value?: undefined; error: string };

/** A number in `raw`, or the words for why it isn't one; `''` is `empty`'s answer. */
export function parseNumber(raw: string, rules: { integer?: boolean; min?: number; max?: number } = {}): Parsed {
    const text = raw.replace(/[\s  ]/g, '');
    if (rules.integer && /[.,]/.test(text)) return { error: 'web.studio.settings.whole_number' };
    if (/^-?[1-9]\d{0,2}((,\d{3})+(\.\d*)?|(\.\d{3})+(,\d*)?)$/.test(text)) return { error: 'web.studio.settings.ambiguous_number' };
    const point = text.includes(',') && !text.includes('.') && /^-?\d*,\d+$/.test(text) ? text.replace(',', '.') : text;
    if (!/^-?(\d+(\.\d*)?|\.\d+)$/.test(point)) return { error: rules.integer ? 'web.studio.settings.whole_number' : 'web.studio.settings.number' };
    const value = Number(point);
    if (!Number.isFinite(value)) return { error: 'web.studio.settings.number' };
    if (rules.integer && !Number.isInteger(value)) return { error: 'web.studio.settings.whole_number' };
    if ((rules.min != null && value < rules.min) || (rules.max != null && value > rules.max)) return { error: 'problem.out_of_range' };
    return { value };
}

/** As `parseNumber`, but an empty field is `null` (no value, no limit). */
export function parseOptional(raw: string, rules: { integer?: boolean; min?: number; max?: number } = {}): { value: number | null; error?: undefined } | { value?: undefined; error: string } {
    return raw.trim() === '' ? { value: null } : parseNumber(raw, rules);
}
