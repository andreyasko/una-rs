/** Payments in words: a price with its term, a day, by the catalog's language. */
import { catalog, loadRenderer, t } from '../app/i18n';
import { money } from '../app/money';
import type { Period } from './model';

const locale = () => catalog()?.locale ?? 'en';

export const amount = (minor: number, currency: string): string => money(minor, currency, locale());

/** `answer`, once a price can be written too: its term is a plural, whose renderer comes on its own and would leave the line empty until then, then push down what is under it. */
export const withWords = <T,>(answer: Promise<T>): Promise<T> => Promise.all([answer, loadRenderer()]).then(([a]) => a);

/** "€9.99 a month", "€25.00 for 3 months", "€99.00, for good". */
export function price(p: { amount: number; currency: string; period: Period | null; recurring: boolean }): string {
    const price = amount(p.amount, p.currency);
    return p.period ? t(`web.payments.${p.recurring ? 'each' : 'for'}.${p.period.unit}`, { price, count: p.period.count }) : t('web.payments.for_good', { price });
}

/** The day of `iso`, in words; without Russian's closing "г.", whose point would stand beside a sentence's own. */
export function day(iso: string | null | undefined): string {
    if (!iso) return '';
    return new Intl.DateTimeFormat(locale(), { dateStyle: 'medium' }).format(new Date(iso)).replace(/\sг\.$/, '');
}
