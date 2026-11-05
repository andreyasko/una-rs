/** Calls `back` when the browser's connection comes back. */
export function onConnectionBack(back: () => void): () => void {
    if (typeof window === 'undefined') return () => {};
    window.addEventListener('online', back);
    return () => window.removeEventListener('online', back);
}
