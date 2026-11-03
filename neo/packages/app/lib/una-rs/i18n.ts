/**
 * una-rs's message catalog (`GET /api/v1/i18n/{locale}`): the text of its own
 * keys, such as page titles (`page.posts`), menu labels and problem codes
 * (`problem.invalid_code`). NEO's strings stay in NEO's translations.
 * The page shell reads it on the server, so this file has no React code;
 * components use `useCatalog` from `./use-catalog`.
 */
import type { Schema } from 'una-rs-client';
import { unaRsRequest } from './http';

export type Messages = Record<string, string>;

export const TTL_MS = 5 * 60_000;
const cache = new Map<string, { at: number; messages: Promise<Messages> }>();

/** The catalog for `locale`, or the site's default when una-rs has no such locale. Cached a few minutes. */
export function catalog(locale = 'en'): Promise<Messages> {
    const key = locale.toLowerCase();
    const hit = cache.get(key);
    if (hit && Date.now() - hit.at < TTL_MS) return hit.messages;
    const messages = unaRsRequest<Schema<'MessageCatalog'>>(`/api/v1/i18n/${encodeURIComponent(key)}`).then((r) => {
        if (r.status === 200 && r.body) return r.body.messages;
        if (key !== 'en') return catalog('en');
        cache.delete(key);
        return {};
    });
    cache.set(key, { at: Date.now(), messages });
    return messages;
}

/** A message with its `{name}` arguments filled in. */
export function format(message: string, args: Record<string, string | number> = {}): string {
    return message.replace(/\{(\w+)\}/g, (all, name: string) => (name in args ? String(args[name]) : all));
}
