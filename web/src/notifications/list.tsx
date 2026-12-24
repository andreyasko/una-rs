/**
 * A notification as a row, and rows as a list: what the notifications page
 * and the bell's quick view both show.
 *
 * A row is who, what and when: the actor's picture (an icon for a notice of
 * the site's own, or of someone who is gone), the kind's sentence in
 * the catalog's words with the actor's name set off (and "and 2 others"
 * when the API grouped several people into it), and how long ago, with the
 * date in full as its title; under the sentence, what the item is called,
 * when the API names it. It is a link when the notification says where it
 * leads (logic.ts, "Targets"), and following it marks it read. An unread
 * row carries a dot and says so in words.
 *
 * Nothing here is HTML from the API: names and titles are text nodes.
 */
import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { catalog, has, t } from '../app/i18n';
import type { Args } from '../app/message';
import { Avatar } from '../frame/frame';
import { Icon } from '../frame/icon';
import { about, ago, around, describe, NAME, who, type Notification } from './logic';
import { clock, fresh, read } from './store';
import './notifications.css';

const locale = () => catalog()?.locale ?? 'en';

/** The row's sentence around the actor's name: before, the name, after; the name empty when the words have no actor. */
function sentence(n: Notification): [string, string, string] {
    const line = describe(n, has);
    const name = n.actor?.display_name ?? t('web.notifications.someone');
    const group = who(n.actors);
    const people = group ? t(group.key, group.others === undefined ? { actor: NAME } : { actor: NAME, others: group.others }) : NAME;
    const args: Args = { ...line.args, actor: people };
    for (const [name, key] of Object.entries(line.worded ?? {})) args[name] = t(key);
    const text = t(line.key, args);
    const cut = around(text);
    return cut ? [cut[0], name, cut[1]] : [text, '', ''];
}

function When(props: { at: string }): JSX.Element {
    const relative = () => {
        const a = ago(props.at, clock());
        return new Intl.RelativeTimeFormat(locale(), { numeric: 'auto' }).format(a.value, a.unit);
    };
    const full = () => new Intl.DateTimeFormat(locale(), { dateStyle: 'medium', timeStyle: 'short' }).format(new Date(props.at));
    return (
        <time class="note-time" datetime={props.at} title={full()}>
            {relative()}
        </time>
    );
}

export function Row(props: { n: Notification; onFollow?: () => void }): JSX.Element {
    const href = () => describe(props.n, has).href;
    const unread = () => !props.n.read || fresh().has(props.n.id);
    const body = () => {
        const [before, name, after] = sentence(props.n);
        return (
            <>
                <Show
                    when={props.n.actor}
                    fallback={
                        <span class="avatar" aria-hidden="true">
                            <Icon name={describe(props.n, has).icon} />
                        </span>
                    }
                >
                    {(a) => <Avatar name={a().display_name} src={a().avatar} />}
                </Show>
                <span class="note-text">
                    <span class="note-words" data-ui="notification-words">
                        {before}
                        <Show when={name}>
                            <bdi class="note-actor">{name}</bdi>
                        </Show>
                        {after}
                    </span>
                    <Show when={about(props.n)}>
                        {(title) => (
                            <q class="note-about" data-ui="notification-about">
                                <bdi>{title()}</bdi>
                            </q>
                        )}
                    </Show>
                    <When at={props.n.updated_at} />
                </span>
                <Show when={unread()}>
                    <span class="note-dot" aria-hidden="true" />
                    <span class="visually-hidden">{t('web.notifications.unread')}</span>
                </Show>
            </>
        );
    };
    return (
        <li class="note" tabindex="-1" data-ui="notification" data-id={props.n.id} data-kind={props.n.kind} data-unread={unread() ? '' : undefined}>
            <Show when={href()} fallback={<div class="note-body">{body()}</div>}>
                {(to) => (
                    <a
                        class="note-body"
                        href={to()}
                        onClick={() => {
                            read([props.n.id]);
                            props.onFollow?.();
                        }}
                    >
                        {body()}
                    </a>
                )}
            </Show>
        </li>
    );
}

export function Rows(props: { items: Notification[]; label: string; onFollow?: () => void }): JSX.Element {
    return (
        <ul class="notes" aria-label={props.label} data-ui="notification-list">
            <For each={props.items} keyed={(n) => n.id}>
                {(n) => <Row n={n()} onFollow={props.onFollow} />}
            </For>
        </ul>
    );
}

/** Moves focus to a row, by its id, inside `within`: after rows were added by a press, the first of them. */
export function focusRow(within: ParentNode | undefined, id: string | null): void {
    if (!id) return;
    queueMicrotask(() => requestAnimationFrame(() => within?.querySelector<HTMLElement>(`[data-ui="notification"][data-id="${CSS.escape(id)}"]`)?.focus()));
}
