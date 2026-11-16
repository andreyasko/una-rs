/**
 * The bookkeeping behind Settings → Notifications, where every switch saves
 * at once: which answer a switch shows when saves of it overlap or fail, and
 * how an answer changes the list without undoing other switches still being
 * saved. Kept apart from the component so node can test it.
 */
import type { Schema } from 'una-rs-client';

type Setting = Schema<'NotificationSetting'>;
type ChannelSetting = Schema<'ChannelSetting'>;
type Channel = Schema<'Channel'>;

/** One switch of the list: a kind's channel. */
export function cellKey(kind: string, channel: Channel): string {
    return `${kind}/${channel}`;
}

export function cellOf(list: Setting[], kind: string, channel: Channel): ChannelSetting | undefined {
    return list.find((s) => s.kind === kind)?.channels.find((c) => c.channel === channel);
}

/** `list` with one cell replaced; every other cell is the same object as before. */
export function withCell(list: Setting[], kind: string, channel: Channel, cell: ChannelSetting): Setting[] {
    return list.map((s) =>
        s.kind !== kind || !s.channels.some((c) => c.channel === channel)
            ? s
            : { ...s, channels: s.channels.map((c) => (c.channel === channel ? cell : c)) },
    );
}

/**
 * `fresh`, the list as the server answers it now, except for the cells still
 * being saved (`pending`), which stay as `list` shows them.
 */
export function mergeFresh(list: Setting[], fresh: Setting[], pending: (key: string) => boolean): Setting[] {
    return fresh.map((s) => ({
        ...s,
        channels: s.channels.map((c) => (pending(cellKey(s.kind, c.channel)) ? (cellOf(list, s.kind, c.channel) ?? c) : c)),
    }));
}

/**
 * Saves of switches that answer in any order. Each save of a switch begins
 * with the value it shows (the server's, when nothing else of it is being
 * saved) and ends with what the server saved, or nothing when it failed.
 * Ending answers what the switch shows now, or `null` to leave it: a save
 * that a later one of the same switch overtook decides nothing until the
 * last of them ends, and then the switch shows the newest saved value, or
 * the one before the saves when none succeeded.
 */
export class SwitchSaves<V> {
    private next = 0;
    private latest = new Map<string, number>();
    private inFlight = new Map<string, number>();
    private confirmed = new Map<string, { ticket: number; value: V }>();

    begin(key: string, shown: V): number {
        if (!this.pending(key)) this.confirmed.set(key, { ticket: 0, value: shown });
        const ticket = ++this.next;
        this.latest.set(key, ticket);
        this.inFlight.set(key, (this.inFlight.get(key) ?? 0) + 1);
        return ticket;
    }

    end(key: string, ticket: number, saved: V | undefined): { value: V } | null {
        const left = (this.inFlight.get(key) ?? 1) - 1;
        if (left > 0) this.inFlight.set(key, left);
        else this.inFlight.delete(key);
        const confirmed = this.confirmed.get(key);
        if (saved !== undefined && (!confirmed || ticket > confirmed.ticket)) this.confirmed.set(key, { ticket, value: saved });
        if (this.latest.get(key) !== ticket && left > 0) return null;
        const value = this.confirmed.get(key);
        return value ? { value: value.value } : null;
    }

    pending(key: string): boolean {
        return (this.inFlight.get(key) ?? 0) > 0;
    }
}
