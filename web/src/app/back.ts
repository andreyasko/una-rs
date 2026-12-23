/**
 * How far back the page before this one is, when an entry this app made is behind the page (an item's Back,
 * member/crumbs.tsx, UpBar): past the page's own `#fragment` moves, so Back from an item read
 * down to its comments leaves it. `null` when the page was opened from outside, and Back would leave the app.
 * Reads the `{ i, e }` the router keeps in history (app/router.tsx).
 */
export function backToApp(): number | null {
    const state = history.state as { i?: number; e?: number } | null;
    const i = state?.i ?? 0;
    const e = state?.e ?? i;
    return e > 0 ? e - 1 - i : null;
}
