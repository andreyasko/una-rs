/**
 * The app's words, from una-rs's catalog (`GET /i18n/{locale}`): every
 * module's messages in one language, with the admins' overrides, the
 * direction it's written in and, for plurals borrowed from another
 * language, that language. The server never sends prose; this is where the
 * app turns keys and problem codes into text.
 *
 * Which language: a member's is `account.locale` (always one the site
 * serves); a guest's is the one they picked here, else the first of the
 * browser's languages the site serves (by tag, then by base language), else
 * the site's default.
 */
import { createSignal } from 'solid-js';
import { get, type MessageCatalog, type SiteLanguages } from './api';
import { formatMessage, type Args } from './message';
import { remember, recall } from './storage';

const [catalog, setCatalog] = createSignal<MessageCatalog | null>(null);
const [languages, setLanguages] = createSignal<SiteLanguages | null>(null);

export { catalog, languages };

/** The message for `key` in the current language; the key itself when the catalog has none, so a missing one shows. */
export function t(key: string, args?: Args): string {
    const c = catalog();
    const message = c?.messages[key];
    if (message === undefined || c === null) return key;
    return formatMessage(message, args, c.plurals[key] ?? c.locale);
}

/** Whether the catalog has `key`. */
export const has = (key: string) => catalog()?.messages[key] !== undefined;

const loading = new Map<string, Promise<MessageCatalog>>();
function fetchCatalog(locale: string): Promise<MessageCatalog> {
    let p = loading.get(locale);
    if (!p) {
        p = get<MessageCatalog>(`/i18n/${encodeURIComponent(locale)}`);
        p.catch(() => loading.delete(locale));
        loading.set(locale, p);
    }
    return p;
}

/** Starts loading the language a guest saw last, before anyone knows which it will be. */
export function prefetchRemembered() {
    const last = recall('una.locale');
    if (last) void fetchCatalog(last).catch(() => {});
}

export async function loadLanguages(): Promise<SiteLanguages> {
    const l = await get<SiteLanguages>('/i18n');
    setLanguages(l);
    return l;
}

/** The language for a guest, from what they chose here and what the browser prefers. */
export function guestLocale(site: SiteLanguages): string {
    const served = site.languages.map((l) => l.locale);
    const pick = (tag: string | null | undefined) => {
        if (!tag) return null;
        const lower = tag.toLowerCase();
        return served.find((s) => s === lower) ?? served.find((s) => s === lower.split('-')[0]) ?? null;
    };
    for (const tag of [recall('una.locale'), ...navigator.languages]) {
        const found = pick(tag);
        if (found) return found;
    }
    return site.default;
}

/** Shows the app in `locale`: loads its catalog and sets `lang` and `dir` on the page. */
export async function applyLocale(locale: string): Promise<void> {
    const c = await fetchCatalog(locale);
    setCatalog(c);
    const root = document.documentElement;
    root.lang = c.locale;
    root.dir = c.direction;
    remember('una.locale', c.locale);
}
