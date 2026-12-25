/**
 * What the member's writes do to what is shown before the server answers,
 * and how that is taken back: pure, so scripts/test-social.mjs runs it in
 * Node.
 *
 * - `Social`: an item's counts and the viewer's own marks, as the bar under
 *   it shows them. A press changes it at once (`react`, `vote`, `favorite`,
 *   `repost`); the server's answer then replaces the counts (`settled`, from
 *   `GET /content/{id}/social`), and a refusal puts back what was there
 *   (`attempt`). One write at a time; a press meanwhile waits for its turn
 *   (`inTurn`).
 * - `Thread`: one level of a comment thread (an item's comments, or one
 *   comment's replies) as it is loaded page by page. A comment being sent is
 *   in it at once, marked `pending`; the server's answer replaces it
 *   (`sent`), a refusal takes it out (`unsent`). `merged` folds in a page
 *   read again (the newest page, when others may have written), and says
 *   which comments are new.
 */

export type Social = {
    comments: number;
    reactions: number;
    /** By kind, once the server said: a feed's item carries only the total. */
    counts: Record<string, number> | null;
    reposts: number;
    /** Votes up minus votes down, once the server said. */
    score: number | null;
    reaction: string | null;
    vote: number | null;
    favorited: boolean;
    reposted: boolean;
};

/** `GET /content/{id}/social`, as far as the bar reads it. */
export type Summary = {
    stats: { comments: number; reactions: number; reposts: number; score: number; reaction_counts: Record<string, number> };
    mine?: { reaction: string | null; vote: number | null; favorite: boolean } | null;
};

const bump = (counts: Record<string, number> | null, kind: string | null, by: number) => {
    if (!counts || !kind) return counts;
    const next = { ...counts, [kind]: Math.max(0, (counts[kind] ?? 0) + by) };
    if (!next[kind]) delete next[kind];
    return next;
};

/** The viewer's reaction becomes `kind`; null takes it away. One reaction per viewer, as una-rs keeps it. */
export function react(s: Social, kind: string | null): Social {
    if (s.reaction === kind) return s;
    const total = s.reactions + (kind ? 1 : 0) - (s.reaction ? 1 : 0);
    return { ...s, reaction: kind, reactions: Math.max(0, total), counts: bump(bump(s.counts, s.reaction, -1), kind, 1) };
}

/** The viewer's vote becomes `value` (1, -1); null takes it away. */
export function vote(s: Social, value: number | null): Social {
    if (s.vote === value) return s;
    return { ...s, vote: value, score: s.score === null ? null : s.score + (value ?? 0) - (s.vote ?? 0) };
}

export const favorite = (s: Social, on: boolean): Social => ({ ...s, favorited: on });

export function repost(s: Social, on: boolean): Social {
    if (s.reposted === on) return s;
    return { ...s, reposted: on, reposts: Math.max(0, s.reposts + (on ? 1 : -1)) };
}

/** The counts and the viewer's marks as the server has them now. Reposts are the activity's, which it doesn't say here. */
export function settled(s: Social, summary: Summary): Social {
    return {
        ...s,
        comments: summary.stats.comments,
        reactions: summary.stats.reactions,
        counts: summary.stats.reaction_counts,
        reposts: s.reposted ? Math.max(summary.stats.reposts, 1) : summary.stats.reposts,
        score: summary.stats.score,
        reaction: summary.mine ? summary.mine.reaction : s.reaction,
        vote: summary.mine ? summary.mine.vote : s.vote,
        favorited: summary.mine ? summary.mine.favorite : s.favorited,
    };
}

/** What the page's own copy of an item says of the bar's counts and marks; undefined where it doesn't say. */
export type Copy = { [K in Exclude<keyof Social, 'counts'>]?: Social[K] };

/**
 * The page's copy went from `was` to `now`: only what changed in it is taken. The rest may be older than what the bar
 * shows, as a reaction given here isn't in a copy that then hears of the viewer's vote alone.
 */
export function caughtUp(s: Social, was: Copy, now: Copy): Social {
    const next = { ...s };
    const take = <K extends keyof Copy>(k: K) => {
        const value = now[k];
        if (value !== undefined && value !== was[k]) next[k] = value as Social[K];
    };
    (['comments', 'reactions', 'reposts', 'score', 'reaction', 'vote', 'favorited', 'reposted'] as const).forEach(take);
    // By kind is only what the server said for the old total.
    if (next.reactions !== s.reactions) next.counts = null;
    return next;
}

/**
 * Shows `next` at once, then makes the write. Its answer may say how things are now (a function of what is shown);
 * a refusal puts back what was shown before, and is thrown on for the caller to say. Answers what is shown in the end.
 */
export async function attempt<T>(state: { get: () => T; set: (value: T) => void }, next: (now: T) => T, write: () => Promise<((now: T) => T) | void>): Promise<T> {
    const before = state.get();
    state.set(next(before));
    try {
        const after = await write();
        if (after) state.set(after(state.get()));
        return state.get();
    } catch (e) {
        state.set(before);
        throw e;
    }
}

/** A press to be written: what it is about (a reaction, a vote), what it shows and its write, as `attempt` takes them. */
export type Press<T> = {
    what: string;
    next: (now: T) => T;
    write: () => Promise<((now: T) => T) | void>;
    /** Hears what is shown once the write was accepted. */
    done?: (now: T) => void;
};

/**
 * One write at a time. A press while another is on its way waits for its turn, the last one about the same thing only:
 * whoever pressed Like and then Love wants Love. `heard.waiting` is told which wait, to be shown over what is there, so
 * the running write's answer or its refusal doesn't hide them. A refusal doesn't stop the ones behind it.
 */
export function inTurn<T>(
    state: { get: () => T; set: (value: T) => void },
    heard: { waiting: (presses: Press<T>[]) => void; busy: (on: boolean) => void; refused: (e: unknown) => void },
): (press: Press<T>) => Promise<void> {
    let waiting: Press<T>[] = [];
    let running = false;
    const wait = (presses: Press<T>[]) => heard.waiting((waiting = presses));
    return async (press) => {
        if (running) return wait([...waiting.filter((p) => p.what !== press.what), press]);
        running = true;
        heard.busy(true);
        for (let now: Press<T> | undefined = press; now; now = waiting[0]) {
            if (now === waiting[0]) wait(waiting.slice(1));
            try {
                const shown = await attempt(state, now.next, now.write);
                now.done?.(shown);
            } catch (e) {
                heard.refused(e);
            }
        }
        running = false;
        heard.busy(false);
    };
}

/** A comment as a thread holds it: `id` is the server's, or a made-up key while it is being sent. */
export type Entry<C extends { id: string }> = { key: string; comment: C; pending: boolean };

export type Thread<C extends { id: string }> = {
    entries: Entry<C>[];
    /** The cursor for the page after the last one loaded; null when that was the last. */
    next: string | null;
    /** The cursor the last loaded page was asked with (null: the first page): asked again, it answers what was written since. */
    last: string | null;
};

export const emptyThread = <C extends { id: string }>(): Thread<C> => ({ entries: [], next: null, last: null });

const entry = <C extends { id: string }>(comment: C): Entry<C> => ({ key: comment.id, comment, pending: false });

/** A page appended: the first, or the one `thread.next` asked for (`cursor`). */
export function appended<C extends { id: string }>(thread: Thread<C>, page: { items: C[]; next_cursor: string | null }, cursor: string | null): Thread<C> {
    const known = new Set(thread.entries.map((e) => e.comment.id));
    return { entries: [...thread.entries, ...page.items.filter((c) => !known.has(c.id)).map(entry)], next: page.next_cursor, last: cursor };
}

/** A comment being sent, shown at the end at once. */
export function sending<C extends { id: string }>(thread: Thread<C>, key: string, comment: C): Thread<C> {
    return { ...thread, entries: [...thread.entries, { key, comment, pending: true }] };
}

/** The server took it: the comment as it answered, in the pending one's place (or already there, read by a refresh). */
export function sent<C extends { id: string }>(thread: Thread<C>, key: string, comment: C): Thread<C> {
    const there = thread.entries.some((e) => !e.pending && e.comment.id === comment.id);
    return {
        ...thread,
        // Its key stays, so the row that showed it being sent is the row that shows it sent.
        entries: there ? thread.entries.filter((e) => e.key !== key) : thread.entries.map((e) => (e.key === key ? { key, comment, pending: false } : e)),
    };
}

/** The server refused it: taken out again. */
export const unsent = <C extends { id: string }>(thread: Thread<C>, key: string): Thread<C> => ({ ...thread, entries: thread.entries.filter((e) => e.key !== key) });

export const replaced = <C extends { id: string }>(thread: Thread<C>, comment: C): Thread<C> => ({
    ...thread,
    entries: thread.entries.map((e) => (e.comment.id === comment.id ? { ...e, comment } : e)),
});

/** A comment deleted here while replies hang under it, as una-rs answers it from then on: still replied to, not edited or deleted. */
export const placeholder = <C extends { id: string; viewer: { can_edit: boolean; can_delete: boolean } | null }>(c: C): C => ({
    ...c,
    author: null,
    body: '',
    edited_at: null,
    deleted: true,
    viewer: c.viewer && { ...c.viewer, can_edit: false, can_delete: false },
});

export const removed = <C extends { id: string }>(thread: Thread<C>, id: string): Thread<C> => ({ ...thread, entries: thread.entries.filter((e) => e.comment.id !== id) });

/**
 * The newest loaded page read again (asked with `thread.last`): comments it has that the thread lacks are `fresh`,
 * and ones the thread has are as the page says now (an edit, a reply count). Nothing is taken out: a page may be
 * cut where another began. Pending ones stay last. Only when every page is loaded (`next` null) is there a newest page.
 */
export function merged<C extends { id: string }>(thread: Thread<C>, page: { items: C[]; next_cursor: string | null }): { thread: Thread<C>; fresh: C[] } {
    const byId = new Map(page.items.map((c) => [c.id, c]));
    const known = new Set(thread.entries.filter((e) => !e.pending).map((e) => e.comment.id));
    const fresh = page.items.filter((c) => !known.has(c.id));
    const entries = thread.entries.map((e) => (!e.pending && byId.has(e.comment.id) ? { ...e, comment: byId.get(e.comment.id)! } : e));
    return { thread: { ...thread, entries, next: thread.next ?? page.next_cursor }, fresh };
}

/** `fresh` comments shown: before the pending ones, which are the viewer's own and newest. */
export function shown<C extends { id: string }>(thread: Thread<C>, fresh: C[]): Thread<C> {
    const known = new Set(thread.entries.map((e) => e.comment.id));
    const add = fresh.filter((c) => !known.has(c.id)).map(entry);
    const at = thread.entries.findIndex((e) => e.pending);
    const entries = at < 0 ? [...thread.entries, ...add] : [...thread.entries.slice(0, at), ...add, ...thread.entries.slice(at)];
    return { ...thread, entries };
}

// ---------- A comment named by the address ----------

/**
 * The comment an address's fragment names, and the one it replies to: `#comment-12`, or `#comment-12-in-7` for a
 * reply to 7 (what a notification's link writes, notifications/logic.ts `anchor`), so the thread can open the
 * replies it is among.
 */
export function commentAt(hash: string): { id: string; parent: string | null } | null {
    const m = /^#comment-(\d+)(?:-in-(\d+))?$/.exec(hash);
    return m ? { id: m[1]!, parent: m[2] ?? null } : null;
}

// ---------- Polls ----------

/** A poll as far as voting in it reads it (`Poll`). */
export type PollLike = {
    results_visible: boolean;
    viewer?: { voted?: string | null; can_vote: boolean } | null;
};

/**
 * What a poll shows: its answers to choose from while the viewer may still vote, else how the votes went (once
 * they voted, or when they may not). Asked for (`asked`), the results are shown before voting where the poll
 * shows them to everyone. una-rs counts a vote once and for good, so there is no way back from having voted.
 */
export function pollMode(poll: PollLike, asked: boolean): 'vote' | 'results' {
    const v = poll.viewer;
    if (!v || v.voted || !v.can_vote) return 'results';
    return asked && poll.results_visible ? 'results' : 'vote';
}

/**
 * The poll as the page has it now (`came`, from the change stream or the page read again) against what this view
 * shows (`shown`): the newer copy, unless it hasn't heard of the viewer's own vote yet, which `shown` has from the
 * vote's answer.
 */
export function followed<P extends PollLike>(shown: P, came: P): P {
    return shown.viewer?.voted && !came.viewer?.voted ? shown : came;
}

// ---------- Who reacted ----------

/** A tab of who reacted: every reaction (`kind` null) or one kind, with how many. */
export type Tab = { kind: string | null; count: number };

/** The tabs: all reactions, then each kind that has any, in the site's order (`kinds`) and then any other. */
export function tabsOf(total: number, counts: Record<string, number> | null, kinds: string[]): Tab[] {
    const by = counts ?? {};
    const order = [...kinds.filter((k) => (by[k] ?? 0) > 0), ...Object.keys(by).filter((k) => !kinds.includes(k) && (by[k] ?? 0) > 0)];
    return [{ kind: null, count: total }, ...order.map((kind) => ({ kind, count: by[kind] ?? 0 }))];
}
