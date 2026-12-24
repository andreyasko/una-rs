/**
 * The first page of each list a profile's sections showed (sections.tsx), held so that going back to a section draws
 * its rows at once while they are asked for again.
 *
 * All of it is one viewer's: sections.tsx has the member store forget it with what else it holds when the viewer
 * changes (member/store.ts, `dropped`). An answer asked for before that is the last viewer's, so it isn't held either.
 */
export type HeldPages<T> = {
    get(key: string): T | undefined;
    /** Counts how often everything was forgotten: read before a page is asked for, and given back with it. */
    era(): number;
    /** Holds `page`, unless everything was forgotten since `era`. */
    keep(key: string, page: T, era: number): void;
    drop(key: string): void;
    forget(): void;
};

/** Holds up to `max` pages; the one held longest ago goes first. */
export function heldPages<T>(max: number): HeldPages<T> {
    const pages = new Map<string, T>();
    let era = 0;
    return {
        get: (key) => pages.get(key),
        era: () => era,
        keep(key, page, asked) {
            if (asked !== era) return;
            pages.delete(key);
            pages.set(key, page);
            if (pages.size > max) pages.delete(pages.keys().next().value!);
        },
        drop: (key) => void pages.delete(key),
        forget() {
            pages.clear();
            era++;
        },
    };
}

/** Whether a first page answered with `status` says the list isn't the viewer's to see (any more): its rows go. */
export const closed = (status: number): boolean => status === 401 || status === 403 || status === 404;
