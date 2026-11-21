/**
 * The una-rs API on the same origin. Types come from una-rs's OpenAPI
 * document through the generated client's schema (openapi-typescript),
 * read by path: this app shares no code with neo/ and changes nothing
 * there. Type-only, so a build doesn't need the file.
 */
import type { components } from '../../neo/packages/una-rs-client/src/schema';

export type Branding = components['schemas']['Branding'];
export type Discovery = components['schemas']['Discovery'];
export type ResolvedPage = components['schemas']['ResolvedPage'];

const PREFIX = '/api/v1';

/** A problem the API answered, by its stable `code`. */
export class ApiError extends Error {
    constructor(
        public status: number,
        public code: string,
    ) {
        super(code);
    }
}

export async function get<T>(path: string): Promise<T> {
    const res = await fetch(PREFIX + path, {
        credentials: 'same-origin',
        headers: { accept: 'application/json' },
    });
    if (!res.ok) {
        const problem = (await res.json().catch(() => ({}))) as { code?: string };
        throw new ApiError(res.status, problem.code ?? `http_${res.status}`);
    }
    return (await res.json()) as T;
}
