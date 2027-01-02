/** What the stores of threads are made of: a signal that can be read back at once, and a read that never overlaps itself. */
import { createSignal } from 'solid-js';

/** A signal read back at once after a write, which Solid's own isn't until the change settles. */
export function held<T>(first: T): { get: () => T; now: () => T; set: (next: T) => void } {
    let value = first;
    const [get, set] = createSignal<{ of: T }>({ of: first });
    return { get: () => get().of, now: () => value, set: (next) => void set({ of: (value = next) }) };
}

/** `read`, one at a time: asked for again while it is on its way, it runs once more after, for what came since. */
export function inTurn(read: () => Promise<void>): () => Promise<void> {
    let running = false;
    let again = false;
    return async () => {
        again = true;
        if (running) return;
        running = true;
        try {
            while (again) {
                again = false;
                await read();
            }
        } finally {
            running = false;
        }
    };
}
