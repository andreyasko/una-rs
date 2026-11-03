/** On the web una-rs's session is an HttpOnly cookie (see `session.ts` for native). */
export async function authHeaders(): Promise<Record<string, string>> {
    return {};
}

export async function saveSession(_token: string | null): Promise<void> {}

export const SESSION_CLIENT = 'web' as const;
