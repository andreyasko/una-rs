/**
 * A new thread, `/threads/new` (docs/web-member-threads.md, "Starting a thread"), beside the list of every group's: which
 * group and which of its channels it goes in, and the composer. The group the list is filtered by is chosen already, and
 * so is whichever is the only one. Nothing is made until the message is sent, and the thread it starts opens in its place.
 */
import { createEffect, createMemo, createSignal, createUniqueId, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Me, Profile } from '../app/api';
import { t } from '../app/i18n';
import { problemText } from '../app/problems';
import { Icon } from '../frame/icon';
import { Writer } from '../messages/writer';
import * as api from './api';
import { whyNoStart } from './channel';
import type { Channel } from './model';

export type Groups = { kind: 'loading' } | { kind: 'failed'; error: unknown } | { kind: 'ready'; groups: readonly Profile[] };
type Channels = { kind: 'loading' } | { kind: 'failed'; error: unknown } | { kind: 'ready'; channels: readonly Channel[] };

const only = <T,>(all: readonly T[]): T | undefined => (all.length === 1 ? all[0] : undefined);

export function NewThread(props: {
    groups: Groups;
    /** The group to begin with, when the viewer came from its threads. */
    group: string | null;
    me: Me;
    back: string;
    start: (channel: Channel, html: string, media: readonly string[]) => Promise<void>;
}): JSX.Element {
    const id = createUniqueId();
    const groups = () => (props.groups.kind === 'ready' ? props.groups.groups : []);
    const [picked, setPicked] = createSignal<string | null>(null);
    const group = createMemo(() => groups().find((g) => g.id === (picked() ?? props.group)) ?? only(groups()));
    const [named, setNamed] = createSignal<string | null>(null);
    const [error, setError] = createSignal('');

    const [read, setRead] = createSignal<ReadonlyMap<string, Channels>>(new Map());
    const channelsOf = createMemo((): Channels | null => {
        const g = group();
        return g ? (read().get(g.id) ?? { kind: 'loading' }) : null;
    });
    const load = (g: string) => {
        const put = (channels: Channels) => setRead((was) => new Map(was).set(g, channels));
        api.channels(g, false).then((channels) => put({ kind: 'ready', channels }), (e: unknown) => put({ kind: 'failed', error: e }));
    };
    const asked = new Set<string>();
    createEffect(
        () => group()?.id,
        (g) => {
            if (g === undefined || asked.has(g)) return;
            asked.add(g);
            load(g);
        },
    );

    const channels = () => {
        const c = channelsOf();
        return c?.kind === 'ready' ? c.channels : [];
    };
    const open = () => channels().filter((c) => whyNoStart(c) === null);
    const channel = () => open().find((c) => c.id === named()) ?? only(open());
    /** Why nothing can be started, in words: there is no channel for it in any group, or in this one. */
    const nowhere = () => {
        if (props.groups.kind === 'ready' && !groups().length) return t('web.threads.new.nowhere');
        const first = channels()[0];
        return first && !open().length ? whyNoStart(first) : null;
    };
    const failed = () => {
        const c = channelsOf();
        return props.groups.kind === 'failed' ? problemText(props.groups.error) : c?.kind === 'failed' ? problemText(c.error) : '';
    };

    const send = async (html: string, media: readonly { id: string }[]): Promise<boolean> => {
        const c = channel();
        if (!c) {
            setError(t(group() ? 'web.threads.new.channel_required' : 'web.threads.new.group_required'));
            document.getElementById(`${id}-${group() ? 'channel' : 'group'}`)?.focus();
            return false;
        }
        await props.start(c, html, media.map((m) => m.id));
        return true;
    };
    return (
        <div class="tpane" data-ui="thread-new-pane">
            <header class="tpane-head">
                <a class="button ghost icon tpane-back" href={props.back} data-ui="thread-back" aria-label={t('web.threads.title')} title={t('web.threads.title')}>
                    <Icon name="arrow-left" />
                </a>
                <div class="tpane-words">
                    <h1>{t('web.threads.new')}</h1>
                </div>
            </header>
            <div class="tpane-scroll tnew">
                <Show when={nowhere()}>
                    {(why) => (
                        <p class="muted" data-ui="thread-nowhere">
                            {why()}
                        </p>
                    )}
                </Show>
                <Show when={failed()}>
                    <p class="form-error" role="alert">
                        {failed()}
                    </p>
                </Show>
                <Show when={props.groups.kind !== 'ready' || groups().length}>
                    <div class="tnew-fields">
                        <div class="ui-field">
                            <label class="ui-label" for={`${id}-group`}>
                                {t('web.threads.group')}
                            </label>
                            <select
                                class="ui-input"
                                id={`${id}-group`}
                                data-ui="thread-new-group"
                                onChange={(e) => {
                                    setPicked(e.currentTarget.value || null);
                                    setError('');
                                }}
                            >
                                <Show when={!group()}>
                                    <option value="" selected>
                                        {t('web.threads.new.group')}
                                    </option>
                                </Show>
                                <For each={groups()}>
                                    {(g) => (
                                        <option value={g.id} selected={group()?.id === g.id}>
                                            {g.display_name}
                                        </option>
                                    )}
                                </For>
                            </select>
                        </div>
                        <div class="ui-field">
                            <label class="ui-label" for={`${id}-channel`}>
                                {t('web.threads.channel')}
                            </label>
                            {/* Its choices are the group's: none until there is one. */}
                            <select
                                class="ui-input"
                                id={`${id}-channel`}
                                data-ui="thread-new-channel"
                                disabled={!channels().length}
                                aria-busy={channelsOf()?.kind === 'loading' ? 'true' : undefined}
                                onChange={(e) => {
                                    setNamed(e.currentTarget.value || null);
                                    setError('');
                                }}
                            >
                                <Show when={!channel()}>
                                    <option value="" selected>
                                        {t('web.threads.new.channel')}
                                    </option>
                                </Show>
                                <For each={channels()}>
                                    {(c) => (
                                        <option value={c.id} selected={channel()?.id === c.id} disabled={whyNoStart(c) !== null}>
                                            {whyNoStart(c) === null ? c.name : t('web.threads.new.admins', { name: c.name })}
                                        </option>
                                    )}
                                </For>
                            </select>
                        </div>
                    </div>
                    <Show when={channel()?.purpose}>
                        <p class="muted small" data-ui="thread-new-purpose">
                            {channel()?.purpose}
                        </p>
                    </Show>
                </Show>
                <Show when={error()}>
                    <p class="form-error" role="alert" data-ui="thread-new-error">
                        {error()}
                    </p>
                </Show>
            </div>
            <Show when={nowhere() === null}>
                <Writer label={t('web.messages.first_label')} placeholder={t('web.messages.first')} slot="thread-new" me={props.me} refusal={null} send={(html, media) => send(html, media)} />
            </Show>
        </div>
    );
}
