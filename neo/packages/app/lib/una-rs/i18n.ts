/**
 * una-rs's message catalog (`GET /api/v1/i18n/{locale}`): the text of its own
 * keys, such as page titles (`page.posts`), menu labels and problem codes
 * (`problem.invalid_code`). NEO's strings stay in NEO's translations.
 * The page shell reads it on the server, so this file has no React code;
 * components use `useCatalog` from `./use-catalog`.
 */
import type { Schema } from 'una-rs-client';
import { createCatalogs } from './catalogs';
import { unaRsRequest } from './http';
import * as store from './store';

export { TTL_MS, pluralLanguage, translate, type Catalog, type Messages } from './catalogs';

/**
 * `catalog(locale)`: the messages for a language, or English's when una-rs
 * has no such locale, cached a few minutes. `catalogWithPlurals(locale)`:
 * the same with what its plurals are chosen by, for `translate`.
 * `seedCatalog(locale, messages)` starts the cache from the messages a page
 * came with (`seedFromPage`).
 */
export const { catalog, catalogWithPlurals, seedCatalog } = createCatalogs({
    request: (locale) => unaRsRequest<Schema<'MessageCatalog'>>(`/api/v1/i18n/${encodeURIComponent(locale)}`),
    getMeta: (key) => store.getMeta(key),
    setMeta: (key, value) => store.setMeta(key, value),
});

/**
 * A message with its `{name}` arguments filled in; `{{` is a brace itself.
 * Its plurals need the language it is written in: `translate` knows it.
 */
export { format, plain, plainCatalog } from './format';
