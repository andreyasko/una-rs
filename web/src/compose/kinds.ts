/** Which kinds the composer offers besides its own update. Pure: scripts/test-compose.mjs runs it in Node. */

export type Kind = { href: string; label: string; icon?: string | null };

/**
 * The site's other kinds to make, from its add menu: all but the feed's Update (this box) and, in a group, a new
 * group; each opens its form, in the group when there is one (a form without a group field ignores it).
 */
export function otherKinds(items: readonly Kind[], contextId: string | null): Kind[] {
    return items
        .filter((k) => !k.href.startsWith('/feed') && !(contextId && k.href.startsWith('/groups/')))
        .map((k) => ({ ...k, href: contextId ? `${k.href}${k.href.includes('?') ? '&' : '?'}context_id=${encodeURIComponent(contextId)}` : k.href }));
}
