/**
 * `notify(...)` shows a toast. Notes wait here until the toast region
 * (`ui/toast.tsx`, a lazy chunk) is on the page; the frame mounts it the
 * first time `wanted()` turns true.
 */
import { createSignal } from 'solid-js';
import type { Note } from '../ui/toast';

const queue: Note[] = [];
let shown: ((note: Note) => void) | null = null;
const [wanted, setWanted] = createSignal(false);
export { wanted };

export function notify(note: Note) {
    // A problem with nothing to say (the person closed the dialog it asked with) shows nothing.
    if (!note.title) return;
    if (shown) shown(note);
    else {
        queue.push(note);
        setWanted(true);
    }
}

/** For the region: what waited, then every new note. */
export function listen(show: (note: Note) => void): () => void {
    shown = show;
    for (const note of queue.splice(0)) show(note);
    return () => {
        if (shown === show) shown = null;
    };
}
