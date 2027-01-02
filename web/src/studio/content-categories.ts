/**
 * What Studio's Categories works out before it draws or sends anything: the
 * tree in display order, who sees a category once the ones above it have
 * their say, which positions a move writes, where a category may go, and a
 * short key made from a name. Nothing here asks una-rs, so test-studio.mjs
 * runs it as it is.
 */

/** A category of either kind; a post's has no parent, icon, description or limit. */
export type Category = {
    id: string;
    slug: string;
    name: string;
    position: number;
    parent_id?: string | null;
    description?: string;
    icon?: string | null;
    /** Roles that see it: `null` for everyone, and an empty list for nobody. */
    visible_to?: string[] | null;
};

export type Row = {
    category: Category;
    /** 0 for one at the top. */
    depth: number;
    /** Its place among those with the same parent, and how many they are. */
    at: number;
    count: number;
    /** The roles that see it, those above it counted; `null` for everyone. */
    seen: string[] | null;
};

/**
 * The icons a category may have: those the members' pages draw (`CATEGORY_GLYPHS`, cards/glyphs.tsx; test-studio.mjs
 * compares them). Named here, as taking them from there would move that file into a chunk of its own for every page.
 */
export const CATEGORY_ICONS: readonly string[] = [
    'layout-grid',
    'megaphone',
    'messages-square',
    'sparkles',
    'palette',
    'code-xml',
    'smartphone',
    'calendar',
    'circle-question-mark',
    'star',
    'shield-check',
    'trending-up',
    'coffee',
    'wrench',
    'book-open',
    'flame',
    'hash',
    'folder',
    'users',
    'pin',
    'lock',
    'check',
];

/** Levels una-rs allows (`MAX_DEPTH`). */
export const MAX_DEPTH = 4;

const parentOf = (all: readonly Category[], c: Category) => all.find((x) => x.id === c.parent_id);
/** Those with the same parent, in the order una-rs lists them; one whose parent is gone counts as at the top. */
const childrenOf = (all: readonly Category[], id: string | null) => all.filter((c) => (parentOf(all, c)?.id ?? null) === id);

export const siblingsOf = (all: readonly Category[], id: string): Category[] => {
    const it = all.find((c) => c.id === id);
    return it ? childrenOf(all, parentOf(all, it)?.id ?? null) : [];
};

export const hasChildren = (all: readonly Category[], id: string) => all.some((c) => c.parent_id === id);

/** Two limits, one inside the other: the roles both let in. */
const within = (outer: string[] | null, own: string[] | null | undefined): string[] | null =>
    own == null ? outer : outer === null ? own : outer.filter((r) => own.includes(r));

/** Every category as a row, each followed by those inside it. */
export function rows(all: readonly Category[]): Row[] {
    const out: Row[] = [];
    const walk = (parent: string | null, depth: number, outer: string[] | null) => {
        const here = childrenOf(all, parent);
        here.forEach((category, at) => {
            const seen = within(outer, category.visible_to);
            out.push({ category, depth, at, count: here.length, seen });
            walk(category.id, depth + 1, seen);
        });
    };
    walk(null, 0, null);
    return out;
}

/**
 * The positions to write so that `id` comes at `to` among its siblings:
 * as few as will do, since each is a change of its own. They come last
 * first, so that a run cut short leaves the others in their order.
 */
export function moved(all: readonly Category[], id: string, to: number): { id: string; position: number }[] {
    const order = siblingsOf(all, id);
    const from = order.findIndex((c) => c.id === id);
    if (from < 0 || to < 0 || to >= order.length || to === from) return [];
    const [it] = order.splice(from, 1);
    order.splice(to, 0, it!);
    const before = order[to - 1];
    let last = before ? before.position + 1 : order[to + 1]!.position - 1;
    const writes = [{ id, position: last }];
    for (const c of order.slice(to + 1)) {
        if (c.position > last) break;
        last += 1;
        writes.push({ id: c.id, position: last });
    }
    return writes.reverse();
}

/** Where a new one goes among those with this parent: after them all. */
export function lastPosition(all: readonly Category[], parent: string | null): number {
    const here = childrenOf(all, parent);
    return here.length ? Math.max(...here.map((c) => c.position)) + 1 : 0;
}

/** The categories `id` may go inside: not itself, not one inside it, and none that would make the tree too deep. `null` is a new one. */
export function parents(all: readonly Category[], id: string | null): Row[] {
    const list = rows(all);
    const at = id === null ? -1 : list.findIndex((r) => r.category.id === id);
    let end = at + 1;
    let height = 1;
    if (at >= 0) {
        while (end < list.length && list[end]!.depth > list[at]!.depth) {
            height = Math.max(height, list[end]!.depth - list[at]!.depth + 1);
            end += 1;
        }
    }
    return list.filter((r, i) => (at < 0 || i < at || i >= end) && r.depth + 1 + height <= MAX_DEPTH);
}

/** A short key from a name: its Latin letters without their marks, digits and dashes; empty when there are none. */
export function slugFrom(name: string): string {
    return name
        .normalize('NFKD')
        .replace(/\p{M}+/gu, '')
        .toLowerCase()
        .replace(/[^a-z0-9]+/g, '-')
        .slice(0, 48)
        .replace(/^-+|-+$/g, '');
}

export const slugOk = (slug: string) => /^[a-z0-9-]{1,48}$/.test(slug);

const same = (a: unknown, b: unknown) => JSON.stringify(a ?? null) === JSON.stringify(b ?? null);

/**
 * What an edit sends. A change replaces the whole category, so what the form
 * left as it was `opened` is sent as it is `now`: a limit someone else put on
 * it meanwhile stays.
 */
export function merged(opened: Category, now: Category, edited: Partial<Category>): Category {
    const out: Record<string, unknown> = { ...now };
    for (const [key, value] of Object.entries(edited)) {
        if (!same(value, opened[key as keyof Category])) out[key] = value;
    }
    return out as Category;
}
