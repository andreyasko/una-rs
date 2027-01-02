/**
 * The first page of the viewer's threads as the change stream keeps it
 * (docs/web-member-threads.md, "Live updates"): sent whole when anything in
 * their groups or their own marks changes it. The list of threads shows it,
 * and an open channel learns from it of the threads others start.
 */
import { badges, setBadges } from '../app/live';
import { hold, onChange, onFrame, type Frame } from '../app/realtime';
import { readAhead, type Summary, type SummaryPage } from './model';

const TYPE = 'threads';
type Heard = {
    profile: string;
    /** The page as the server sent it last: held again at its version, it is sent only if it is another now. */
    version: string;
    items: readonly Summary[];
    /** The count and the cursor of the last round, and the count the menu shows for it. */
    count: number | undefined;
    cursor: string | undefined;
    shown: number;
};
const nothing = (profile: string): Heard => ({ profile, version: '', items: [], count: undefined, cursor: undefined, shown: 0 });
let last = nothing('');
/** The `active_at` each thread was read to here, which the server may not have heard yet when it speaks of it. */
const readTo = new Map<string, string>();

const ahead = (t: Summary): boolean => readAhead(t, readTo.get(t.id));
const show = (count: number): void => {
    last.shown = Math.max(0, count);
    if (badges().threads !== last.shown) setBadges({ ...badges(), threads: last.shown });
};

/** What a round counts as unread, less the threads read here since. */
function counted({ type, data }: Frame): void {
    const count = data?.badges?.threads;
    if (type !== 'sync' || count === undefined) return;
    // A frame about something held says the last round's count again, however old it is.
    const again = count === last.count && data?.cursor === last.cursor;
    last.count = count;
    last.cursor = data?.cursor;
    show(again ? last.shown : count - last.items.filter(ahead).length);
}

/** Hears the first page of `profile`'s threads as it is now and each time it changes; answers how to stop. */
export function followThreads(profile: string, heard: (page: SummaryPage) => void): () => void {
    if (last.profile !== profile) {
        last = nothing(profile);
        readTo.clear();
    }
    const stop = onChange((change) => {
        if (change.type !== TYPE || change.id !== profile || !change.data) return;
        const page = change.data as SummaryPage;
        last.version = change.version ?? '';
        last.items = page.items;
        heard({ ...page, items: page.items.map((t) => (ahead(t) ? { ...t, unread: false } : t)) });
    });
    const stopFrames = onFrame(counted);
    const release = hold({ type: TYPE, id: profile, version: last.version });
    return () => {
        stop();
        stopFrames();
        release();
    };
}

/**
 * A thread is being read here, to its `active_at`: the menu stops counting it now, not when the server has heard and
 * says so. Answers how to take that back when the server couldn't be told.
 */
export function readHere(thread: string, activeAt: string): () => void {
    const was = readTo.get(thread);
    const listed = last.items.find((t) => t.id === thread);
    const counts = !!listed?.unread && !ahead(listed);
    readTo.set(thread, activeAt);
    const lowered = counts && !!listed && ahead(listed) && (badges().threads ?? 0) > 0;
    if (lowered) show((badges().threads ?? 0) - 1);
    return () => {
        if (readTo.get(thread) !== activeAt) return;
        if (was === undefined) readTo.delete(thread);
        else readTo.set(thread, was);
        if (lowered) show((badges().threads ?? 0) + 1);
    };
}
