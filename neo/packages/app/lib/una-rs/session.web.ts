/** On the web una-rs's session is an HttpOnly cookie (see `session.ts` for native). */
export async function authHeaders(): Promise<Record<string, string>> {
    return {};
}

export async function saveSession(_token: string | null): Promise<void> {}

export const SESSION_CLIENT = 'web' as const;

/**
 * Whether there may be a session to ask una-rs about. The session cookie is
 * HttpOnly, but its script-readable CSRF copy (`una_csrf`) is set and cleared
 * with it, so without one the viewer is a guest and `/me` would answer 401.
 * `cookie` is the viewer's Cookie header when the web server asks.
 */
export async function mayHaveSession(cookie?: string): Promise<boolean> {
    const jar = cookie ?? (typeof document !== 'undefined' ? document.cookie : '');
    return /(?:^|;\s*)una_csrf=[^;]+/.test(jar);
}
