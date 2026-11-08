/**
 * NEO's socket channels (`subscribe(channel, event, cb)` from `ui/atoms/socket`)
 * on una-rs, which has no Pusher server: components subscribe here, and what
 * arrives on una-rs's own socket is turned into the events they expect
 * (`lib/una-rs/messenger.ts` for the messenger's `bx_messenger` channel).
 */
type Callback = (data: any) => void;

const listeners = new Map<string, Set<Callback>>();

const key = (channel: string, event: string) => `${channel}\u0000${event}`;

export function subscribe(channel: string, event: string, cb: Callback): () => void {
    const k = key(channel, event);
    let set = listeners.get(k);
    if (!set) listeners.set(k, (set = new Set()));
    set.add(cb);
    return () => {
        set.delete(cb);
        if (!set.size) listeners.delete(k);
    };
}

export function emit(channel: string, event: string, data: unknown) {
    for (const cb of [...(listeners.get(key(channel, event)) ?? [])]) {
        try {
            cb(data);
        } catch (error) {
            console.warn('una-rs bus listener failed', error);
        }
    }
}

/** Whether anyone listens: the messenger listens to the conversation it has open. */
export function listening(channel: string, event: string): boolean {
    return !!listeners.get(key(channel, event))?.size;
}
