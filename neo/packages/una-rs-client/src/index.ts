/**
 * Typed client for the una-rs API. `schema.ts` and `blocks.ts` are generated
 * from una-rs's OpenAPI document (`yarn workspace una-rs-client generate`);
 * don't edit them.
 */
import createClient, { type ClientOptions } from 'openapi-fetch';
import type { BlockData, BlockKind } from './blocks';
import type { components, paths as relative } from './schema';

export type { components } from './schema';

/** The API's version prefix; the document's `servers` URL. */
export const API_PREFIX = '/api/v1';

/**
 * The API's paths as requests send them from the site's origin. The
 * document's paths are relative to its `servers`, which carries the prefix.
 */
export type paths = { [P in keyof relative as `${typeof API_PREFIX}${P & string}`]: relative[P] };
export { BLOCK_ENDPOINTS, PAGED_BLOCKS, type BlockData, type BlockKind } from './blocks';
export {
    MAX_PLURAL_BRANCHES,
    PLURAL_CATEGORIES,
    formatMessage,
    messageArguments,
    messagePlurals,
    pluralCategory,
    pluralExamples,
    pluralNumbers,
    type MessageFlaw,
    type MessagePlural,
    type PluralBranch,
    type PluralCategory,
    type PluralFlaw,
} from './message';

/** A schema from the una-rs API document, by name: `Schema<'Post'>`. */
export type Schema<Name extends keyof components['schemas']> = components['schemas'][Name];

/**
 * A value of one of the document's enums, or one a newer server added:
 * `Open<Schema<'Visibility'>>`. Nothing checks answers at run time, so a
 * value this client wasn't built with arrives as it is; type the place that
 * reads it with this, and a `switch` then needs its `default`. The enums
 * `schema.ts` generates are closed, which is right for what a client sends.
 */
export type Open<T extends string> = T | (string & {});

/**
 * A block of a resolved page with its `data` typed by `kind`; narrow on
 * `kind` to get that kind's data. A server newer than this client can send
 * kinds it doesn't list, so check `kind` against `BlockData` before casting.
 */
export type TypedBlock<K extends BlockKind = BlockKind> = K extends BlockKind
    ? Omit<Schema<'ResolvedBlock'>, 'kind' | 'data'> & { kind: K; data?: BlockData[K] | null }
    : never;

/**
 * A client for una-rs at `baseUrl` (the origin; paths start with
 * `/api/v1`). Cookies go with requests on web; native passes a bearer
 * token in `headers`.
 */
export function unaRsClient(baseUrl: string, options: Omit<ClientOptions, 'baseUrl'> = {}) {
    return createClient<paths>({ baseUrl, credentials: 'include', ...options });
}

export type UnaRsClient = ReturnType<typeof unaRsClient>;
