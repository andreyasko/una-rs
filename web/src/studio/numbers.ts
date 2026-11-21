/**
 * Numbers as people type them: a decimal comma (`1,5`) as well as a point,
 * spaces between thousands (`10 000`), nothing else. What doesn't read as
 * a number is a field error (the key of its words), never NaN: NaN would go
 * out as JSON `null`, which una-rs reads as "no limit".
 */

export type Parsed = { value: number; error?: undefined } | { value?: undefined; error: string };

/** A number in `raw`, or the words for why it isn't one; `''` is `empty`'s answer. */
export function parseNumber(raw: string, rules: { integer?: boolean; min?: number; max?: number } = {}): Parsed {
    const text = raw.replace(/[\s  ]/g, '');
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
