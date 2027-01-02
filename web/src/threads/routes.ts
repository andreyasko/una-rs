/**
 * Which of the addresses of threads is which (docs/web-member-threads.md,
 * "Addresses"). `/threads` is every thread of the viewer's groups, and
 * `/threads/{id}` a message's own address, as every kind of content has: what
 * a notification or an email links to. A group's channels are under the
 * group, `/groups/{id}/threads`. The member's page reads it on every address
 * to know when to hand the page to the chunk of threads, so it is apart from
 * the rest and tiny. Pure, with no imports: scripts/test-threads.mjs runs it
 * in Node.
 */

export type Screen =
    /** `/threads`: every thread of the viewer's groups. */
    | { kind: 'all' }
    /** `/threads/new`: a thread being started, beside that list. */
    | { kind: 'new' }
    /** `/threads/{id}`: a message and its replies, beside that list. */
    | { kind: 'message'; message: string }
    /** `/groups/{id}/threads`: the group's channels. */
    | { kind: 'channels'; group: string }
    | { kind: 'channel'; group: string; channel: string }
    /** A message and its replies, beside the channel it is in. */
    | { kind: 'thread'; group: string; channel: string; message: string };

/** The screen of threads at `path`, or null for any other address. */
export function threadsAt(path: string): Screen | null {
    const [, listed, at] = /^\/(threads)(?:\/(new|\d{1,19}))?\/*$/.exec(path) ?? [];
    if (listed) return !at ? { kind: 'all' } : at === 'new' ? { kind: at } : { kind: 'message', message: at };
    const [, group, channel, message] = /^\/groups\/(\d{1,19})\/threads(?:\/(\d{1,19})(?:\/(\d{1,19}))?)?\/*$/.exec(path) ?? [];
    if (!group) return null;
    if (!channel) return { kind: 'channels', group };
    return message ? { kind: 'thread', group, channel, message } : { kind: 'channel', group, channel };
}

export const channelsPath = (group: string): string => `/groups/${group}/threads`;
export const channelPath = (group: string, channel: string): string => `/groups/${group}/threads/${channel}`;
export const threadPath = (group: string, channel: string, message: string): string => `/groups/${group}/threads/${channel}/${message}`;
