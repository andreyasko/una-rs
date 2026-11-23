/**
 * The gate (docs/web-member.md): which pages this app answers for a
 * signed-in member, by the list every HTML answer carries (`[web]
 * member_routes`, read in embedded.ts), and where a member on any other
 * page goes (`[web] neo_url`). The server holds the same list and the same
 * rule (crates/una-web/src/gate.rs); scripts/fixtures/member-routes.json
 * holds both matchers to one set of cases.
 *
 * Pure, with no imports: scripts/test-member.mjs runs it in Node.
 */

/** A path's segments, one trailing `/` aside: `/` has none. */
function segments(path: string): string[] {
    let p = path.startsWith('/') ? path.slice(1) : path;
    if (p.endsWith('/')) p = p.slice(0, -1);
    return p ? p.split('/') : [];
}

/** Whether `path` matches one of `routes`: the layout's patterns, where `{name}` is any one segment. */
export function answers(routes: readonly string[], path: string): boolean {
    const asked = segments(path);
    return routes.some((route) => {
        const want = segments(route);
        return want.length === asked.length && want.every((w, i) => (/^\{\w+\}$/.test(w) ? asked[i] !== '' : w === asked[i]));
    });
}

/**
 * The other client's address for where the page is: the operator's address with this page's path, query and
 * fragment after it. Null without one, or with one that isn't a plain http(s) address (the server refuses
 * those at startup; a page from anywhere else isn't trusted to say more). Only the path comes from the page,
 * and a path starts with `/`, so nothing in it names another host.
 */
export function elsewhere(neoUrl: string, where: { pathname: string; search: string; hash: string }): string | null {
    if (!/^https?:\/\/[^/?#@\\\s]+(\/[^?#\\\s]*)?$/i.test(neoUrl) || !where.pathname.startsWith('/')) return null;
    return neoUrl.replace(/\/+$/, '') + where.pathname + where.search + where.hash;
}
