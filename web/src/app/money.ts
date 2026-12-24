/**
 * Money, as una-rs keeps it: a whole number of a currency's minor unit and
 * its ISO 4217 code (docs/payments.md). Shown in the catalog's language,
 * and read from what a person types, here and nowhere else.
 *
 * How many decimals a currency has is said here, not asked of `Intl`: its
 * data gives how amounts are usually written (none for HUF, PKR or IQD),
 * and an amount read that way would be a hundred or a thousand times off.
 *
 * Pure, with no imports: scripts/test-money.mjs runs it in Node.
 */

/** Currencies the payment provider counts whole: no minor unit. */
const WHOLE = new Set(['BIF', 'CLP', 'DJF', 'GNF', 'JPY', 'KMF', 'KRW', 'MGA', 'PYG', 'RWF', 'VND', 'VUV', 'XAF', 'XOF', 'XPF']);
/** Counted in hundredths by the provider though they are written whole: 500 ISK is 50000, and no fraction is taken. */
const WHOLE_IN_HUNDREDTHS = new Set(['ISK', 'UGX']);
/** Currencies of a thousand minor units; the provider takes only amounts whose last digit is 0. */
const THOUSANDTHS = new Set(['BHD', 'IQD', 'JOD', 'KWD', 'LYD', 'OMR', 'TND']);

/** The most one price or order may be, in minor units (una-rs's own limit). */
export const MOST = 9_999_999_999;

/** How many decimals `currency`'s minor unit counts: 0, 2 or 3. */
export function decimals(currency: string): 0 | 2 | 3 {
    const code = currency.toUpperCase();
    return WHOLE.has(code) ? 0 : THOUSANDTHS.has(code) ? 3 : 2;
}

/** `amount` minor units with a point, as a field shows it to be edited: `9.99`, `500`, `1.250`. */
export function plain(amount: number, currency: string): string {
    const n = decimals(currency);
    const digits = String(Math.abs(Math.trunc(amount))).padStart(n + 1, '0');
    const sign = amount < 0 ? '-' : '';
    return n === 0 ? sign + digits : `${sign}${digits.slice(0, -n)}.${digits.slice(-n)}`;
}

/** `amount` minor units of `currency`, written as `locale` does. */
export function money(amount: number, currency: string, locale = 'en'): string {
    const n = WHOLE_IN_HUNDREDTHS.has(currency.toUpperCase()) && amount % 100 === 0 ? 0 : decimals(currency);
    const value = Number(plain(amount, currency));
    try {
        return new Intl.NumberFormat(locale, { style: 'currency', currency, minimumFractionDigits: n, maximumFractionDigits: n }).format(value);
    } catch {
        return `${plain(amount, currency)} ${currency}`;
    }
}

export type Typed = { amount: number; error?: undefined } | { amount?: undefined; error: 'number' | 'ambiguous' | 'decimals' | 'whole' | 'last_zero' | 'range' };

/**
 * What a person typed in `currency`'s units, as minor units: a decimal
 * point or comma, spaces between thousands, nothing else. `1,000` and
 * `1.000` are a thousand to some and one to others, so they are refused as
 * ambiguous (`studio/numbers.ts`), except where the currency has three
 * decimals and that is how its amounts are written. More decimals than the
 * currency has are refused, never rounded. Counted in digits, not floats.
 */
export function typed(raw: string, currency: string): Typed {
    const n = decimals(currency);
    const text = raw.replace(/[\s\u00a0\u202f]/g, '');
    if (!/^\d+([.,]\d+)?$/.test(text)) return { error: /^[1-9]\d{0,2}([.,]\d{3})+([.,]\d+)?$/.test(text) ? 'ambiguous' : 'number' };
    const [whole, part = ''] = text.split(/[.,]/) as [string, string?];
    if (n !== 3 && part.length === 3 && /^[1-9]\d{0,2}$/.test(whole)) return { error: 'ambiguous' };
    if (part && (n === 0 || (WHOLE_IN_HUNDREDTHS.has(currency.toUpperCase()) && !/^0+$/.test(part)))) return { error: 'whole' };
    if (part.length > n) return { error: 'decimals' };
    if (n === 3 && part.length === 3 && !part.endsWith('0')) return { error: 'last_zero' };
    const amount = Number(whole + part.padEnd(n, '0'));
    return amount >= 1 && amount <= MOST ? { amount } : { error: 'range' };
}
