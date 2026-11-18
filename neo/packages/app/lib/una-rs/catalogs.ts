/**
 * una-rs's catalogs as the app keeps them: one entry a language, holding
 * its messages, the language una-rs answered in and the languages its
 * borrowed plurals are chosen by, so the three can't be of different
 * answers. It asks una-rs and the device's store through what it is given
 * and imports only `./format`, so tests run it as it is; the app's own is
 * made in `./i18n`.
 */
import { format } from './format.ts';

export type Messages = Record<string, string>;

/**
 * A catalog (`GET /api/v1/i18n/{locale}`). `locale` is the language una-rs
 * answered in (`ru` for `ru-RU`). `plurals` names, for a message with a
 * plural that the language borrows from another (its base language, or the
 * last fallback, English), that language; `null` when it isn't known: a
 * copy kept by an older app, or a server from before plurals.
 */
export type Catalog = { locale: string; messages: Messages; plurals: Record<string, string> | null };

/** una-rs's answer for a catalog: `body` is `null` when it couldn't be reached (`status` 503) or sent none. */
export type CatalogAnswer = { status: number; body: { locale?: string; messages: Messages; plurals?: Record<string, string> } | null };

export type CatalogSources = {
    request: (locale: string) => Promise<CatalogAnswer>;
    /** The device's store, for when una-rs can't be reached. */
    getMeta: (key: string) => Promise<unknown>;
    setMeta: (key: string, value: unknown) => unknown;
    now?: () => number;
};

export const TTL_MS = 5 * 60_000;

/** Where a whole catalog is kept on the device. Before plurals, the messages alone were kept under `catalog:`. */
const KEPT = 'catalog-full:';
const KEPT_MESSAGES = 'catalog:';

function isCatalog(value: unknown): value is Catalog {
    const kept = value as Partial<Catalog> | null;
    return !!kept && typeof kept === 'object' && typeof kept.locale === 'string' && !!kept.messages && typeof kept.messages === 'object' && kept.plurals !== undefined;
}

export function createCatalogs({ request, getMeta, setMeta, now = Date.now }: CatalogSources) {
    /** `full` is false for a catalog a page came with: its messages, without what its plurals are chosen by. */
    const cache = new Map<string, { at: number; full: boolean; catalog: Promise<Catalog> }>();

    function fetched(key: string): Promise<Catalog> {
        return request(key).then(async (r): Promise<Catalog> => {
            if (r.status === 200 && r.body) {
                const full: Catalog = { locale: (r.body.locale || key).toLowerCase(), messages: r.body.messages, plurals: r.body.plurals ?? null };
                void setMeta(KEPT + key, full);
                return full;
            }
            if (r.status === 503 && r.body === null) {
                // Offline: the catalog as last seen, and asked again next time.
                cache.delete(key);
                const kept = await getMeta(KEPT + key);
                if (isCatalog(kept)) return kept;
                // What an older app kept has no word on plurals: they are read without a language.
                const messages = (await getMeta(KEPT_MESSAGES + key)) as Messages | null | undefined;
                return { locale: key, messages: messages ?? {}, plurals: null };
            }
            if (key !== 'en') return catalogWithPlurals('en');
            cache.delete(key);
            return { locale: key, messages: {}, plurals: {} };
        });
    }

    /**
     * The catalog for `locale` with what its plurals are chosen by, or
     * English's when una-rs has no such locale. Cached a few minutes. Fill
     * a message of it in with `translate`.
     */
    function catalogWithPlurals(locale = 'en'): Promise<Catalog> {
        const key = locale.toLowerCase();
        const hit = cache.get(key);
        if (hit?.full && now() - hit.at < TTL_MS) return hit.catalog;
        const catalog = fetched(key);
        cache.set(key, { at: now(), full: true, catalog });
        return catalog;
    }

    /** The messages for `locale`, or English's when una-rs has no such locale. Cached a few minutes. */
    function catalog(locale = 'en'): Promise<Messages> {
        const key = locale.toLowerCase();
        const hit = cache.get(key);
        // A page's own messages will do here; `catalogWithPlurals` asks for the rest.
        const kept = hit && now() - hit.at < TTL_MS ? hit.catalog : catalogWithPlurals(key);
        return kept.then((c) => c.messages);
    }

    /**
     * Starts the cache for `locale` from the messages a page came with
     * (`seedFromPage`). They are the messages alone: which language
     * answered and what its plurals are chosen by is asked for when a
     * message is filled in.
     */
    function seedCatalog(locale: string, messages: Messages) {
        const key = locale.toLowerCase();
        if (!cache.has(key)) cache.set(key, { at: now(), full: false, catalog: Promise.resolve({ locale: key, messages, plurals: null }) });
    }

    return { catalog, catalogWithPlurals, seedCatalog };
}

/**
 * The language whose rules choose the plurals of the catalog's message for
 * `key`: the one it is written in. `undefined` when the catalog doesn't
 * say, where a plural takes its `=N` branch or `other`.
 */
export function pluralLanguage(from: Catalog, key: string): string | undefined {
    if (!from.plurals) return undefined;
    return Object.prototype.hasOwnProperty.call(from.plurals, key) ? from.plurals[key] : from.locale;
}

/**
 * The catalog's message for `key` with `args` filled in and its plurals
 * chosen by the language it is written in; `''` when the catalog has none.
 */
export function translate(from: Catalog, key: string, args: Record<string, string | number> = {}): string {
    if (!Object.prototype.hasOwnProperty.call(from.messages, key)) return '';
    return format(from.messages[key]!, args, pluralLanguage(from, key));
}
