/**
 * Per-browser conveniences (the language a guest picked, the theme). Storage
 * can be missing or throw (private windows, blocked site data), and the app
 * works the same without it.
 */
export function recall(key: string): string | null {
    try {
        return localStorage.getItem(key);
    } catch {
        return null;
    }
}

export function remember(key: string, value: string | null) {
    try {
        if (value === null) localStorage.removeItem(key);
        else localStorage.setItem(key, value);
    } catch {
        // Not kept; nothing depends on it.
    }
}
