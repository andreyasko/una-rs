/**
 * Typed client for the una-rs API. `schema.ts` is generated from una-rs's
 * OpenAPI document (`yarn workspace una-rs-client generate`); don't edit it.
 */
import createClient, { type ClientOptions } from 'openapi-fetch';
import type { components, paths } from './schema';

export type { components, paths } from './schema';

/** A schema from the una-rs API document, by name: `Schema<'Post'>`. */
export type Schema<Name extends keyof components['schemas']> = components['schemas'][Name];

/**
 * A client for una-rs at `baseUrl` (the origin; paths start with
 * `/api/v1`). Cookies go with requests on web; native passes a bearer
 * token in `headers`.
 */
export function unaRsClient(baseUrl: string, options: Omit<ClientOptions, 'baseUrl'> = {}) {
    return createClient<paths>({ baseUrl, credentials: 'include', ...options });
}

export type UnaRsClient = ReturnType<typeof unaRsClient>;
