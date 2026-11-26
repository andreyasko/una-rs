/**
 * What the tabs of a browser hold, put together for the one socket the sync worker keeps for them all
 * (docs/web-offline.md, "The worker"). Each tab says what it holds and the heads of the lists it shows; the socket
 * is told the union: an entity is held while any tab holds it, and let go when the last one does. A list's head is
 * the oldest any tab shows, so the server answers what each of them lacks (a feed drops what it already has).
 *
 * The worker tells the socket what each call answers (`Told`): nothing when the union didn't change. Pure, so the
 * rules are tested in node (scripts/test-sync.mjs).
 */
import type { Held } from './protocol';

/** Ids are time-ordered, as strings of digits: a longer one is newer (member/model.ts's `newer`). */
export const newer = (a: string, b: string): boolean => a.length > b.length || (a.length === b.length && a > b);

/** What a change to the union says to the socket: `hold` and `release` messages, and heads to send with the hold. */
export type Told = { hold: Held[]; release: Held[]; heads: Record<string, string> | null };

type Tab = { holds: Map<string, Held>; heads: Record<string, string> };
type Holding = { held: Held; by: Set<string> };

const keyOf = (h: { type: string; id: string }) => `${h.type}:${h.id}`;
const bare = ({ type, id, version }: Held): Held => ({ type, id, version });

export class Hub {
    private readonly tabs = new Map<string, Tab>();
    private readonly union = new Map<string, Holding>();
    /** The heads the socket was last told, by list. */
    private toldHeads: Record<string, string> = {};

    has(tab: string): boolean {
        return this.tabs.has(tab);
    }

    /** Tabs that joined and haven't left. */
    get size(): number {
        return this.tabs.size;
    }

    /** A tab's whole state: what it held before and doesn't now is let go. */
    join(tab: string, holds: Held[], heads: Record<string, string>): Told {
        const told: Told = { hold: [], release: [], heads: null };
        const now = new Map(holds.map((h) => [keyOf(h), bare(h)]));
        const was = this.tabs.get(tab);
        for (const key of was?.holds.keys() ?? []) if (!now.has(key)) this.drop(tab, key, told);
        const mine: Tab = { holds: new Map(), heads: { ...heads } };
        this.tabs.set(tab, mine);
        for (const h of now.values()) this.take(tab, mine, h, told);
        told.heads = this.moved();
        return told;
    }

    /** What a tab took and let go since, and its heads when they moved. A tab that never joined is ignored: it joins when it hears of this leader. */
    change(tab: string, hold: Held[], release: Held[], heads?: Record<string, string>): Told {
        const told: Told = { hold: [], release: [], heads: null };
        const mine = this.tabs.get(tab);
        if (!mine) return told;
        for (const h of release) this.drop(tab, keyOf(h), told);
        for (const h of hold) this.take(tab, mine, bare(h), told);
        if (heads) {
            mine.heads = { ...mine.heads, ...heads };
            told.heads = this.moved();
        }
        return told;
    }

    /** A tab went: what only it held is let go. */
    leave(tab: string): Told {
        const told: Told = { hold: [], release: [], heads: null };
        const mine = this.tabs.get(tab);
        if (!mine) return told;
        for (const key of [...mine.holds.keys()]) this.drop(tab, key, told);
        this.tabs.delete(tab);
        return told;
    }

    /** Everything held, for a `hello`. */
    holds(): Held[] {
        return [...this.union.values()].map((h) => bare(h.held));
    }

    /** Each shown list's oldest head, for a `hello`, which then counts as told. */
    hello(): { holds: Held[]; heads: Record<string, string> } {
        this.toldHeads = this.heads();
        return { holds: this.holds(), heads: { ...this.toldHeads } };
    }

    /** The heads the socket was last told, by list: what a frame's list entries are above (the store checks it has no hole, docs/web-offline.md). */
    told(): Record<string, string> {
        return { ...this.toldHeads };
    }

    /** Each list any tab shows, at the oldest head one of them shows. */
    heads(): Record<string, string> {
        const out: Record<string, string> = {};
        for (const { heads } of this.tabs.values())
            for (const [list, head] of Object.entries(heads)) if (!(list in out) || newer(out[list], head)) out[list] = head;
        return out;
    }

    /** A frame's changes: a held entity at its new version everywhere, and one gone let go by every tab (the server already has). */
    changed(changes: { type: string; id: string; version?: string | null; gone?: boolean }[]) {
        for (const c of changes) {
            const key = keyOf(c);
            const mine = this.union.get(key);
            if (!mine) continue;
            if (c.gone) {
                this.union.delete(key);
                for (const tab of this.tabs.values()) tab.holds.delete(key);
            } else if (c.version) {
                mine.held.version = c.version;
                for (const tab of mine.by) {
                    const h = this.tabs.get(tab)?.holds.get(key);
                    if (h) h.version = c.version;
                }
            }
        }
    }

    /** A frame's list entries, newest first: the tabs that show the list take them, so its head is the newest now. */
    listed(lists: Record<string, { entries?: { id: string }[] }>) {
        for (const [list, update] of Object.entries(lists)) {
            const top = update.entries?.[0]?.id;
            if (!top) continue;
            for (const tab of this.tabs.values()) if (list in tab.heads && newer(top, tab.heads[list])) tab.heads[list] = top;
            if (!(list in this.toldHeads) || newer(top, this.toldHeads[list])) this.toldHeads[list] = top;
        }
    }

    private take(tab: string, mine: Tab, h: Held, told: Told) {
        const key = keyOf(h);
        mine.holds.set(key, h);
        const holding = this.union.get(key);
        if (!holding) {
            this.union.set(key, { held: { ...h }, by: new Set([tab]) });
            told.hold.push(bare(h));
            return;
        }
        holding.by.add(tab);
        // The API answered it anew in this tab: the server is told that version, and answers if it has another.
        if (holding.held.version !== h.version) {
            holding.held.version = h.version;
            told.hold.push(bare(h));
        }
    }

    private drop(tab: string, key: string, told: Told) {
        this.tabs.get(tab)?.holds.delete(key);
        const holding = this.union.get(key);
        if (!holding?.by.delete(tab) || holding.by.size > 0) return;
        this.union.delete(key);
        told.release.push(bare(holding.held));
    }

    /** Heads the socket should hear: a list it wasn't told, or one shown from further down than it was told. */
    private moved(): Record<string, string> | null {
        const now = this.heads();
        let out: Record<string, string> | null = null;
        for (const [list, head] of Object.entries(now))
            if (!(list in this.toldHeads) || newer(this.toldHeads[list], head)) {
                (out ??= {})[list] = head;
                this.toldHeads[list] = head;
            }
        return out;
    }
}
