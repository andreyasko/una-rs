/**
 * What the messenger's screens share: a picture, a conversation's name and
 * picture, times as a messenger says them, and the words for a refusal.
 * Everything here is text but a message's `body_html` (message.tsx), which
 * una-rs sanitized when it was saved.
 */
import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Problem } from '../app/api';
import { catalog, has, t } from '../app/i18n';
import { problemText } from '../app/problems';
import { nameParts, others, type Conversation, type Profile } from './model';

const locale = () => catalog()?.locale ?? 'en';

/** A profile's page. */
export const profilePath = (p: { id: string; kind?: string }) => (p.kind === 'group' ? `/groups/${p.id}` : `/profiles/${p.id}`);

/** A profile's picture, or its first letter. */
export function Face(props: { p: { display_name: string; avatar?: string | null } | null | undefined; size?: 'small' }): JSX.Element {
    return (
        <span class={`msg-face${props.size ? ` ${props.size}` : ''}`} aria-hidden="true">
            <Show when={props.p?.avatar} fallback={(props.p?.display_name.trim()[0] ?? '?').toUpperCase()}>
                <img src={`${props.p?.avatar}?size=thumb`} alt="" width="40" height="40" loading="lazy" />
            </Show>
        </span>
    );
}

/** A conversation's name in words: a title, or its other members' names. */
export function nameOf(c: Conversation, me: string | null | undefined): string {
    const n = nameParts(c, me);
    if (n.title) return n.title;
    if (!n.names.length) return t('web.messages.only_you');
    let list: string;
    try {
        list = new Intl.ListFormat(locale(), { style: 'long', type: 'conjunction' }).format(n.names);
    } catch {
        list = n.names.join(', ');
    }
    return n.more ? t('web.messages.and_others', { names: n.names.join(', '), count: n.more }) : list;
}

/** A conversation's picture: the other member's, two of a group's, a talk's first letter. */
export function ConversationFace(props: { c: Conversation; me: string | null | undefined }): JSX.Element {
    const rest = () => others(props.c, props.me);
    return (
        <Show when={!props.c.context && rest().length > 1} fallback={<Face p={props.c.context || !rest()[0] ? { display_name: props.c.title ?? '#', avatar: null } : rest()[0]} />}>
            <span class="msg-faces" aria-hidden="true">
                <For each={rest().slice(0, 2)}>{(p) => <Face p={p} size="small" />}</For>
            </span>
        </Show>
    );
}

/** A talk's chip: "Group chat", "Event chat". */
export function ContextChip(props: { c: Conversation }): JSX.Element {
    return (
        <Show when={props.c.context}>
            {(x) => <span class="chip msg-chip" data-ui="conversation-context">{t(x().kind === 'group' ? 'web.messages.group_chat' : 'web.messages.event_chat')}</span>}
        </Show>
    );
}

/** The time of the last message in the inbox: the hour today, the weekday this week, the date before. */
export function shortTime(iso: string, now = Date.now()): string {
    try {
        const at = new Date(iso);
        const today = new Date(now);
        if (at.toDateString() === today.toDateString()) return new Intl.DateTimeFormat(locale(), { timeStyle: 'short' }).format(at);
        if (now - at.getTime() < 6 * 24 * 3600_000) return new Intl.DateTimeFormat(locale(), { weekday: 'short' }).format(at);
        return new Intl.DateTimeFormat(locale(), { dateStyle: 'medium' }).format(at);
    } catch {
        return iso.slice(0, 10);
    }
}

/** A message's time: the hour; the whole date and time in `title`. */
export const clock = (iso: string): string => {
    try {
        return new Intl.DateTimeFormat(locale(), { timeStyle: 'short' }).format(new Date(iso));
    } catch {
        return iso.slice(11, 16);
    }
};
export const whole = (iso: string): string => {
    try {
        return new Intl.DateTimeFormat(locale(), { dateStyle: 'full', timeStyle: 'short' }).format(new Date(iso));
    } catch {
        return iso;
    }
};

/** A day divider's words: Today, Yesterday, else the date. `dayKey` is what tells days apart. */
export const dayKey = (iso: string): string => new Date(iso).toDateString();
export function dayWords(iso: string, now = Date.now()): string {
    const d = new Date(iso);
    if (d.toDateString() === new Date(now).toDateString()) return t('web.messages.today');
    if (d.toDateString() === new Date(now - 24 * 3600_000).toDateString()) return t('web.messages.yesterday');
    try {
        return new Intl.DateTimeFormat(locale(), { dateStyle: 'long' }).format(d);
    } catch {
        return iso.slice(0, 10);
    }
}

/** Why the viewer may not write, or why a message wasn't taken: the catalog's words for the code. */
export function refusal(code: string | null | undefined, args?: Record<string, string>): string {
    const key = `web.messages.refused.${code}`;
    return code && has(key) ? t(key, args) : problemText(new Problem(0, code ?? 'internal'));
}
