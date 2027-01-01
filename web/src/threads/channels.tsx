/**
 * The first column of threads (docs/web-member-threads.md): the way back to
 * the group, and its channels in the order its admins gave them. Whoever runs
 * the group makes channels here, the first of which turns threads on in it,
 * and opens an archived one again from its page.
 */
import { createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { problemText } from '../app/problems';
import { Icon } from '../frame/icon';
import type { Group } from '../groups/model';
import { sectionPath } from '../groups/routes';
import { Wait } from '../ui/wait';
import type { Channel } from './model';
import { channelPath } from './routes';
import type { Threads } from './store';

export type ChannelsProps = {
    group: Group;
    threads: Threads;
    /** The channel shown beside it. */
    open: string | null;
    /** Whether this column is the page: its heading is the page's then. */
    heading: boolean;
    /** Whether the viewer makes channels here. */
    runs: boolean;
    onNew: (opener: HTMLElement) => void;
};

export function Channels(props: ChannelsProps): JSX.Element {
    const state = () => props.threads.channels();
    const channels = () => {
        const s = state();
        return s.kind === 'ready' ? s.channels : [];
    };
    const problem = () => {
        const s = state();
        return s.kind === 'failed' ? problemText(s.error) : '';
    };
    return (
        <div class="tch" data-ui="channels">
            <a class="tch-back" href={sectionPath(props.group.id, 'timeline')} data-ui="threads-group">
                <Icon name="arrow-left" />
                <span>{props.group.display_name}</span>
            </a>
            <div class="tch-head">
                <Show when={props.heading} fallback={<h2 id="threads-heading">{t('web.threads.title')}</h2>}>
                    <h1 id="threads-heading">{t('web.threads.title')}</h1>
                </Show>
                <Show when={props.runs}>
                    <button type="button" class="button ghost icon small" data-ui="channel-new" aria-haspopup="dialog" aria-label={t('web.threads.new_channel')} title={t('web.threads.new_channel')} onClick={(e) => props.onNew(e.currentTarget)}>
                        <Icon name="plus" />
                    </button>
                </Show>
            </div>
            <Show when={state().kind === 'loading'}>
                <Wait part />
            </Show>
            <Show when={problem()}>
                <p class="form-error" role="alert">
                    {problem()}
                </p>
            </Show>
            <Show when={channels().length}>
                <ChannelList channels={channels()} group={props.group.id} open={props.open} label={t('web.threads.channels')} />
            </Show>
            <Show when={props.runs}>
                <Archived group={props.group.id} threads={props.threads} open={props.open} />
            </Show>
        </div>
    );
}

function ChannelList(props: { channels: readonly Channel[]; group: string; open: string | null; label: string }): JSX.Element {
    return (
        <ul class="tch-list" aria-label={props.label}>
            <For each={props.channels} keyed={(c) => c.id}>
                {(c) => (
                    <li>
                        <a href={channelPath(props.group, c().id)} data-ui="channel-link" data-id={c().id} aria-current={props.open === c().id ? 'page' : undefined}>
                            <Icon name="hash" />
                            <span>{c().name}</span>
                        </a>
                    </li>
                )}
            </For>
        </ul>
    );
}

/** The archived channels, asked for when they are opened. */
function Archived(props: { group: string; threads: Threads; open: string | null }): JSX.Element {
    const [shown, setShown] = createSignal(false);
    const [channels, setChannels] = createSignal<readonly Channel[] | null>(null);
    const [error, setError] = createSignal<unknown>(null);
    const toggle = () => {
        const next = !shown();
        setShown(next);
        if (!next) return;
        setError(null);
        props.threads.archived().then(setChannels, setError);
    };
    return (
        <div class="tch-archived">
            <button type="button" class="button link small" data-ui="channels-archived" aria-expanded={shown() ? 'true' : 'false'} onClick={toggle}>
                {t('web.threads.archived')}
            </button>
            <Show when={shown()}>
                <Show when={!error()} fallback={<p class="form-error" role="alert">{problemText(error())}</p>}>
                    <Show when={channels()} fallback={<Wait part />}>
                        {(list) => (
                            <Show when={list().length} fallback={<p class="muted small">{t('web.threads.archived.none')}</p>}>
                                <ChannelList channels={list()} group={props.group} open={props.open} label={t('web.threads.archived')} />
                            </Show>
                        )}
                    </Show>
                </Show>
            </Show>
        </div>
    );
}
