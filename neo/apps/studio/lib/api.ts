'use client';

import { unaRsClient, type Schema } from 'una-rs-client';

export type { Schema } from 'una-rs-client';

/** una-rs's CSRF cookie, sent back as a header on every change. */
function csrfToken(): string {
    const match = document.cookie.match(/(?:^|;\s*)una_csrf=([^;]*)/);
    return match?.[1] ? decodeURIComponent(match[1]) : '';
}

/** The una-rs API on this origin (next.config.ts rewrites `/api/v1`). */
export const api = unaRsClient(typeof window === 'undefined' ? 'http://localhost' : window.location.origin);

api.use({
    onRequest({ request }) {
        if (request.method !== 'GET') {
            const token = csrfToken();
            if (token) request.headers.set('x-csrf-token', token);
        }
        return request;
    },
});

/** An RFC 9457 problem as una-rs sends it. */
export type Problem = {
    status?: number;
    title?: string;
    code?: string;
    detail?: string;
    errors?: { field: string; code: string; message: string }[];
};

export function problemOf(error: unknown): Problem | null {
    if (!error || typeof error !== 'object') return null;
    return error as Problem;
}

/**
 * What went wrong with a request, or `null` when it went through. The status
 * decides: an error answer without a body leaves openapi-fetch's `error`
 * undefined, and a body that isn't a problem document comes as text. Something
 * that isn't a response (a step that failed before any request) goes by its
 * `error`.
 */
export function failureOf(result: { error?: unknown; response?: Response }): Problem | null {
    const { response, error } = result;
    if (response ? response.ok : error === undefined || error === null) return null;
    if (error && typeof error === 'object') return error as Problem;
    return { status: response?.status, title: response ? `The server answered ${response.status} without saying why.` : 'The request didn’t go through.' };
}

/** A request's outcome as `useLoad` takes it: its data, or what went wrong. It never rejects, so a page waiting on it can't hang. */
export async function answered<T>(request: PromiseLike<{ data?: T; error?: unknown; response?: Response }>): Promise<{ data?: T; error?: unknown }> {
    try {
        const result = await request;
        const failure = failureOf(result);
        return failure ? { error: failure } : { data: result.data };
    } catch (e) {
        return { error: e };
    }
}

/** One sentence for a failed request. */
export function describe(error: unknown): string {
    const problem = problemOf(error);
    if (!problem) return 'Something went wrong.';
    if (problem.errors?.length) return problem.errors.map((e) => e.message).join(' ');
    return problem.detail || problem.title || problem.code || 'Something went wrong.';
}

/** One sentence for a refused request in an app's own words: `sentences` by the problem's code, else what `describe` says. */
export function worded(error: unknown, sentences: Record<string, string>): string {
    const code = problemOf(error)?.code;
    return (code && sentences[code]) || describe(error);
}

/** For a form that shows field errors next to their fields: a pointer to them, or the whole problem. */
export function summarize(error: unknown): string {
    return problemOf(error)?.errors?.length ? 'Some fields need changes; they’re marked in red.' : describe(error);
}

/** Field errors by field path (`blocks[0].params`). */
export function fieldErrors(error: unknown): Record<string, string> {
    const out: Record<string, string> = {};
    for (const e of problemOf(error)?.errors ?? []) out[e.field] = e.message;
    return out;
}

export type Me = Schema<'Me'>;
