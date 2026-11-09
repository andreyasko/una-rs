/**
 * The native app's una-rs session: a bearer token from sign-in, kept in the
 * device's secure storage (Keychain, Keystore) and sent on every request. The
 * web uses una-rs's cookies instead (`session.web.ts`).
 */
import * as SecureStore from 'expo-secure-store';

const KEY = 'una_rs_session';

let token: string | null = null;
let loaded: Promise<void> | null = null;

function load(): Promise<void> {
    loaded ??= SecureStore.getItemAsync(KEY)
        .then((stored) => {
            token = stored;
        })
        .catch(() => {
            token = null;
        });
    return loaded;
}

/** Headers that make una-rs answer as the signed-in viewer. */
export async function authHeaders(): Promise<Record<string, string>> {
    await load();
    return token ? { authorization: `Bearer ${token}` } : {};
}

/** Keeps the token from a native sign-in, or forgets it on sign-out (`null`). */
export async function saveSession(next: string | null): Promise<void> {
    await load();
    token = next;
    if (next) await SecureStore.setItemAsync(KEY, next);
    else await SecureStore.deleteItemAsync(KEY);
}

/** The `client` una-rs sessions are created for on this platform. */
export const SESSION_CLIENT = 'native' as const;

/** Whether there may be a session to ask una-rs about: a token is kept. */
export async function mayHaveSession(_cookie?: string): Promise<boolean> {
    await load();
    return !!token;
}
