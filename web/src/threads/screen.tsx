/**
 * The screens of threads (docs/web-member-threads.md): every group's in one
 * list (all.tsx) at `/threads`, and a group's own channels here, at every
 * address under `/groups/{id}/threads`, filling the main column beside the
 * rail and as tall as the window. Its own width decides the layout (a
 * container query, threads.css): from 960 px the channels, the open channel
 * and the open thread side by side, the third column kept while no thread is
 * open so nothing moves when one is; from 680 px the channels beside one of
 * the other two; below, one at a time, with the phone bar giving way to the
 * composer.
 *
 * Side by side, `/groups/{id}/threads` shows the group's first channel.
 */
import { createEffect, createSignal, lazy, Loading, onCleanup, onSettled, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Problem, type Me } from '../app/api';
import { patient } from '../app/chunks';
import { t } from '../app/i18n';
import { problemText } from '../app/problems';
import { navigate } from '../app/router';
import { suspended } from '../app/session';
import { createTop } from '../frame/fill';
import { useTitle } from '../frame/title';
import * as groups from '../groups/api';
import type { Group } from '../groups/model';
import { groupOf, keepGroup } from '../groups/store';
import { NotFound } from '../pages/not-found';
import { Wait } from '../ui/wait';
import { AllThreads, type Listed } from './all';
import { Channels } from './channels';
import { ChannelView } from './channel';
import { followThreads } from './live';
import type { Channel } from './model';
import { channelPath, threadPath, type Screen } from './routes';
import { createThreads, type Threads } from './store';
import { ThreadPane } from './thread';
import { GroupEdges } from './widths';
import '../social/social.css';
import './threads.css';

const ChannelDialog = lazy(patient(() => import('./dialog').then((m) => ({ default: m.ChannelDialog }))));

/** From this width on, the channels stand beside what is open (threads.css). */
const BESIDE = 680;

type InGroup = Exclude<Screen, Listed>;

export function ThreadsScreen(props: { screen: Screen; me: Me }): JSX.Element {
    const listed = (): Listed | null => (props.screen.kind === 'all' || props.screen.kind === 'message' || props.screen.kind === 'new' ? props.screen : null);
    const inGroup = (): InGroup | null => (props.screen.kind === 'all' || props.screen.kind === 'message' || props.screen.kind === 'new' ? null : props.screen);
    return (
        // Another profile of the viewer's belongs to other groups and has read other threads: all of it is asked for again.
        <Show when={`${props.me.active_profile_id}`} keyed>
            {(profile) => (
                <Show when={inGroup()?.group} keyed fallback={<AllThreads profile={profile} screen={listed() ?? { kind: 'all' }} me={props.me} />}>
                    {(id) => <InGroupScreen group={id} screen={inGroup} me={props.me} />}
                </Show>
            )}
        </Show>
    );
}

const gone = (e: unknown): boolean => e instanceof Problem && (e.status === 404 || e.status === 403);

function Failed(props: { error: unknown }): JSX.Element {
    return (
        <Show when={!gone(props.error)} fallback={<NotFound />}>
            <NotFound mark="!" title={t('web.threads.title')} text={problemText(props.error)} alert ui="threads-failed" />
        </Show>
    );
}

function InGroupScreen(props: { group: string; screen: () => InGroup | null; me: Me }): JSX.Element {
    const [error, setError] = createSignal<unknown>(null);
    const group = () => groupOf(props.group);
    if (!group()) groups.group(props.group).then(keepGroup, setError);
    return (
        <Show when={!error()} fallback={<Failed error={error()} />}>
            <Show when={group()} fallback={<Wait class="page narrow" ui="threads-wait" />}>
                {(g) => <Columns group={g()} screen={props.screen} me={props.me} />}
            </Show>
        </Show>
    );
}

function Columns(props: { group: Group; screen: () => InGroup | null; me: Me }): JSX.Element {
    const threads = createThreads(props.group.id);
    void threads.loadChannels();
    onCleanup(followThreads(props.me.active_profile_id ?? '', threads.started));
    const { ref, top } = createTop();
    let room: HTMLDivElement | undefined;
    const [beside, setBeside] = createSignal(false);
    const measure = new ResizeObserver(() => room && setBeside(room.clientWidth >= BESIDE));
    onSettled(() => {
        if (room) measure.observe(room);
    });
    onCleanup(() => measure.disconnect());

    const first = (): string | null => {
        const s = threads.channels();
        return s.kind === 'ready' ? (s.channels[0]?.id ?? null) : null;
    };
    const kind = () => props.screen()?.kind ?? 'channels';
    const channel = (): string | null => {
        const s = props.screen();
        return s === null || s.kind === 'channels' ? (beside() ? first() : null) : s.channel;
    };
    const thread = (): string | null => {
        const s = props.screen();
        return s?.kind === 'thread' ? s.message : null;
    };
    const runs = () => props.group.viewer?.can_edit === true && !suspended();
    const none = () => {
        const s = threads.channels();
        return s.kind === 'ready' && !s.channels.length;
    };
    useTitle(() => {
        const id = channel();
        const name = id === null ? null : threads.channel(id)?.name;
        if (kind() === 'channels' || !name) return `${t('web.threads.title')} · ${props.group.display_name}`;
        return kind() === 'thread' ? t('web.threads.thread_in', { name }) : `${name} · ${props.group.display_name}`;
    });

    const [asking, setAsking] = createSignal<{ channel: Channel | null; opener: HTMLElement } | null>(null);
    const saved = (c: Channel) => {
        const made = asking()?.channel === null;
        threads.putChannel(c);
        if (made) navigate(channelPath(props.group.id, c.id));
    };
    return (
        // As tall as the window: no footer under it (frame/footer.tsx).
        <div class="threads-room" data-ui="threads-room" data-footer="off" ref={(el: HTMLDivElement) => (room = el)}>
            <div class="threads" data-ui="threads" data-pane={kind()} style={{ '--threads-top': top() }} ref={ref}>
                <section class="threads-channels" aria-labelledby="threads-heading">
                    <Channels group={props.group} threads={threads} open={channel()} heading={kind() === 'channels'} runs={runs()} onNew={(opener) => setAsking({ channel: null, opener })} />
                </section>
                <section class="threads-channel" aria-label={t('web.threads.messages')}>
                    <Show when={channel()} keyed fallback={<NoChannel none={none()} runs={runs()} onNew={(opener) => setAsking({ channel: null, opener })} />}>
                        {(id) => <OpenChannel id={id} group={props.group.id} me={props.me} threads={threads} thread={thread()} heading={kind() === 'channel'} onEdit={(c, opener) => setAsking({ channel: c, opener })} />}
                    </Show>
                </section>
                <section class="threads-thread" aria-label={t('web.threads.thread')}>
                    <Show
                        when={thread()}
                        keyed
                        fallback={
                            <p class="tpane-empty muted" data-ui="thread-none">
                                {t('web.threads.choose')}
                            </p>
                        }
                    >
                        {(id) => <ThreadPane id={id} channel={threads.channel(channel() ?? '') ?? null} me={props.me} threads={threads} where={{ of: (m) => threadPath(props.group.id, channel() ?? '', m), back: channelPath(props.group.id, channel() ?? ''), from: threads.channel(channel() ?? '')?.name ?? t('web.threads.messages') }} />}
                    </Show>
                </section>
                <GroupEdges />
            </div>
            <Show when={asking()}>
                {(a) => (
                    <Loading>
                        <ChannelDialog group={props.group.id} channel={a().channel} opener={a().opener} onSaved={saved} onClosed={() => setAsking(null)} />
                    </Loading>
                )}
            </Show>
        </div>
    );
}

/** Side by side, with no channel to show: the group has none, or they are still being asked for. */
function NoChannel(props: { none: boolean; runs: boolean; onNew: (opener: HTMLElement) => void }): JSX.Element {
    return (
        <Show when={props.none}>
            <div class="threads-empty" data-ui="threads-empty">
                <p>{t(props.runs ? 'web.threads.none_admin' : 'web.threads.none')}</p>
                <Show when={props.runs}>
                    <button type="button" class="button primary" data-ui="channel-first" aria-haspopup="dialog" onClick={(e) => props.onNew(e.currentTarget)}>
                        {t('web.threads.new_channel')}
                    </button>
                </Show>
            </div>
        </Show>
    );
}

/** The channel an address names: from the group's list, or asked for by itself when it isn't there (an archived one). */
function OpenChannel(props: { id: string; group: string; me: Me; threads: Threads; thread: string | null; heading: boolean; onEdit: (c: Channel, opener: HTMLElement) => void }): JSX.Element {
    const [error, setError] = createSignal<unknown>(null);
    const [missing, setMissing] = createSignal(false);
    const channel = () => {
        const c = props.threads.channel(props.id);
        return c?.context_id === props.group ? c : undefined;
    };
    // Once the list has come without it, and once only.
    let asked = false;
    createEffect(
        () => props.threads.channels().kind !== 'loading' && !channel(),
        (absent) => {
            if (!absent || asked) return;
            asked = true;
            props.threads.readChannel(props.id).then((c) => setMissing(c?.context_id !== props.group), setError);
        },
    );
    return (
        <Show
            when={channel()}
            fallback={
                <Show when={missing() || error()} fallback={<Wait part />}>
                    <p class="tpane-empty muted" role="alert" data-ui="channel-gone">
                        {error() ? problemText(error()) : t('web.threads.channel_gone')}
                    </p>
                </Show>
            }
        >
            {(c) => <ChannelView channel={c()} me={props.me} threads={props.threads} open={props.thread} heading={props.heading} onEdit={(opener) => props.onEdit(c(), opener)} />}
        </Show>
    );
}
