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
    /** `/threads/{id}`: a message and its replies, beside that list. */
    | { kind: 'message'; message: string }
    /** `/groups/{id}/threads`: the group's channels. */
    | { kind: 'channels'; group: string }
    | { kind: 'channel'; group: string; channel: string }
    /** A message and its replies, beside the channel it is in. */
    | { kind: 'thread'; group: string; channel: string; message: string };

const isId = (s: string | undefined): s is string => !!s && /^\d{1,19}$/.test(s);

/** The screen of threads at `path`, or null for any other address. */
export function threadsAt(path: string): Screen | null {
    const parts = path.replace(/\/+$/, '').split('/');
    if (parts[0] !== '') return null;
    if (parts[1] === 'threads') {
        if (parts.length === 2) return { kind: 'all' };
        return parts.length === 3 && isId(parts[2]) ? { kind: 'message', message: parts[2] } : null;
    }
    const [, base, group, section, channel, message] = parts;
    if (base !== 'groups' || section !== 'threads' || !isId(group) || parts.length > 6) return null;
    if (parts.length === 4) return { kind: 'channels', group };
    if (!isId(channel)) return null;
    if (parts.length === 5) return { kind: 'channel', group, channel };
    return isId(message) ? { kind: 'thread', group, channel, message } : null;
}

export const channelsPath = (group: string): string => `/groups/${group}/threads`;
export const channelPath = (group: string, channel: string): string => `/groups/${group}/threads/${channel}`;
export const threadPath = (group: string, channel: string, message: string): string => `/groups/${group}/threads/${channel}/${message}`;
