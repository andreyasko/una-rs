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
 *
 * Messages render with `message-simple.ts` in the first load; one with a
 * plural loads the whole renderer (`message.ts`) the first time it is
 * shown, and shows once it has (`t` is reactive to it).
 */
import { createSignal } from 'solid-js';
import { get, type MessageCatalog, type SiteLanguages } from './api';
import { ATTEMPT_MS } from './boot';
import type { Args } from './message';
import { formatSimple } from './message-simple';
import { remember, recall } from './storage';

const [catalog, setCatalog] = createSignal<MessageCatalog | null>(null);
const [languages, setLanguages] = createSignal<SiteLanguages | null>(null);

export { catalog, languages };

type Render = (message: string, args?: Args, language?: string) => string;
const [renderer, setRenderer] = createSignal<Render | null>(null);
let loadingRenderer: Promise<unknown> | null = null;
/** Loads the whole renderer, for plurals. */
export function loadRenderer() {
    loadingRenderer ??= import('./message').then(
        (m) => setRenderer(() => m.formatMessage),
        () => (loadingRenderer = null),
    );
    return loadingRenderer;
}

/** The message for `key` in the current language; the key itself when the catalog has none, so a missing one shows. */
export function t(key: string, args?: Args): string {
    const c = catalog();
    const message = c?.messages[key];
    if (message === undefined || c === null) return key;
    const quick = formatSimple(message, args);
    if (quick !== null) return quick;
    const full = renderer();
    if (full) return full(message, args, c.plurals[key] ?? c.locale);
    void loadRenderer();
    return '';
}

/** Whether the catalog has `key`. */
export const has = (key: string) => catalog()?.messages[key] !== undefined;

/** What una-rs calls something: the words an admin gave it, else its catalog entry's. */
export const nameOf = (words: string, key?: string | null) => words || (key && has(key) ? t(key) : key) || '';

const loading = new Map<string, Promise<MessageCatalog>>();
function fetchCatalog(locale: string, signal?: AbortSignal): Promise<MessageCatalog> {
    let p = loading.get(locale);
    if (!p) {
        // The boot's attempt's limit (it grows with each, and Try again cuts it short), else one of its own, as a
        // prefetch nobody awaits may be the one a later call finds here. Try again shows only after a first
        // failure, when no prefetch is left.
        p = get<MessageCatalog>(`/i18n/${encodeURIComponent(locale)}`, signal ?? AbortSignal.timeout(ATTEMPT_MS));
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

export async function loadLanguages(signal?: AbortSignal): Promise<SiteLanguages> {
    const l = await get<SiteLanguages>('/i18n', signal);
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

/** The site's languages and a catalog as the browser kept them, for a page opened offline (app/offline.tsx). */
export function adoptWords(l: SiteLanguages, c: MessageCatalog) {
    setLanguages(l);
    show(c);
}

/** Shows the app in `locale`: loads its catalog and sets `lang` and `dir` on the page. */
export async function applyLocale(locale: string, signal?: AbortSignal): Promise<void> {
    show(await fetchCatalog(locale, signal));
}

function show(c: MessageCatalog) {
    setCatalog(c);
    const root = document.documentElement;
    root.lang = c.locale;
    root.dir = c.direction;
    remember('una.locale', c.locale);
}
