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

/** One sentence for a failed request. */
export function describe(error: unknown): string {
    const problem = problemOf(error);
    if (!problem) return 'Something went wrong.';
    if (problem.errors?.length) return problem.errors.map((e) => e.message).join(' ');
    return problem.detail || problem.title || problem.code || 'Something went wrong.';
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
