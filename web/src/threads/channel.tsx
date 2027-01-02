/**
 * An open channel (docs/web-member-threads.md, "A channel"): its name and
 * what it is for, the messages that start its threads, the newest at the
 * foot, and the composer that starts one. Earlier ones come as the top is
 * neared, or by the button there, and what is in view stays where it is.
 */
import { createEffect, createSignal, flush, For, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Me } from '../app/api';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { denied } from '../app/session';
import { Icon } from '../frame/icon';
import { Writer } from '../messages/writer';
import { Wait } from '../ui/wait';
import { MessageRow } from './message';
import type { Channel } from './model';
import { channelsPath, threadPath } from './routes';
import type { Threads } from './store';

/** Why the viewer can't start a thread here, in words; null when they can. */
export function whyNoStart(c: Channel): string | null {
    if (c.archived_at !== null) return t('problem.channel_archived');
    if (denied('threads.post') || !c.viewer?.can_reply) return t('web.threads.refused.post');
    return c.viewer.can_start ? null : t('web.threads.refused.start');
}

export function ChannelView(props: { channel: Channel; me: Me; threads: Threads; open: string | null; heading: boolean; onEdit: (opener: HTMLElement) => void }): JSX.Element {
    const c = () => props.channel;
    // The view is a channel's own: another channel is another view (screen.tsx).
    const list = props.threads.threadsOf(props.channel.id);
    void list.refresh();
    const ready = () => {
        const s = list.state();
        return s.kind === 'ready' ? s : null;
    };
    const ids = () => ready()?.ids ?? [];
    const problem = () => {
        const s = list.state();
        return s.kind === 'failed' ? problemText(s.error) : '';
    };
    const stuck = () => {
        const m = list.more();
        return m.kind === 'failed' ? problemText(m.error) : '';
    };

    const again = () => {
        if (document.visibilityState === 'visible') void list.refresh();
    };
    document.addEventListener('visibilitychange', again);
    onCleanup(() => document.removeEventListener('visibilitychange', again));

    // ---------- Scrolling ----------
    let scroller: HTMLDivElement | undefined;
    let atEnd = true;
    const toEnd = () => scroller && (scroller.scrollTop = scroller.scrollHeight);
    const older = async () => {
        if (!scroller) return;
        const below = scroller.scrollHeight - scroller.scrollTop;
        if (!(await list.readMore())) return;
        // Drawn now, then measured: what was in view stays where it was.
        flush();
        scroller.scrollTop = scroller.scrollHeight - below;
    };
    const onScroll = () => {
        if (!scroller) return;
        atEnd = scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 80;
        if (scroller.scrollTop < 600 && ready()?.next && list.more().kind === 'idle') void older();
    };
    // At its newest when it opens, and kept there while the reader is.
    createEffect(
        () => ids().at(-1),
        () => {
            if (atEnd) queueMicrotask(toEnd);
        },
    );

    const [following, setFollowing] = createSignal(false);
    const follow = async () => {
        if (following()) return;
        setFollowing(true);
        try {
            const now = await props.threads.followChannel(c(), !c().viewer?.following);
            notify({ title: t(now.viewer?.following ? 'web.threads.follow.channel_on' : 'web.threads.follow.channel_off'), kind: 'success' });
        } catch (e) {
            notify({ title: problemText(e), kind: 'error' });
        } finally {
            setFollowing(false);
        }
    };

    return (
        <div class="tpane" data-ui="channel" data-id={c().id}>
            <header class="tpane-head">
                <a class="button ghost icon tpane-back" href={channelsPath(c().context_id)} data-ui="channel-back" aria-label={t('web.threads.channels')} title={t('web.threads.channels')}>
                    <Icon name="arrow-left" />
                </a>
                <div class="tpane-words">
                    <Show when={props.heading} fallback={<h2>{c().name}</h2>}>
                        <h1>{c().name}</h1>
                    </Show>
                    <Show when={c().purpose}>
                        <p class="muted" title={c().purpose}>
                            {c().purpose}
                        </p>
                    </Show>
                </div>
                <Show when={c().viewer && c().archived_at === null}>
                    <button
                        type="button"
                        class="button ghost icon"
                        data-ui="channel-follow"
                        aria-pressed={c().viewer?.following ? 'true' : 'false'}
                        aria-disabled={following() ? 'true' : undefined}
                        aria-label={t('web.threads.follow.channel')}
                        title={t('web.threads.follow.channel')}
                        onClick={() => void follow()}
                    >
                        <Icon name="bell" />
                    </button>
                </Show>
                <Show when={c().viewer?.can_manage}>
                    <button type="button" class="button ghost icon" data-ui="channel-edit" aria-haspopup="dialog" aria-label={t('web.threads.edit_channel')} title={t('web.threads.edit_channel')} onClick={(e) => props.onEdit(e.currentTarget)}>
                        <Icon name="settings" />
                    </button>
                </Show>
            </header>
            <div class="tpane-scroll" data-ui="channel-scroll" ref={(el: HTMLDivElement) => (scroller = el)} onScroll={onScroll}>
                <Show when={list.state().kind === 'loading'}>
                    <Wait part />
                </Show>
                <Show when={problem()}>
                    <p class="form-error" role="alert">
                        {problem()}
                    </p>
                    <button type="button" class="button small" onClick={() => void list.refresh()}>
                        {t('web.retry')}
                    </button>
                </Show>
                <Show when={stuck()}>
                    <p class="form-error" role="alert">
                        {stuck()}
                    </p>
                </Show>
                <Show when={ready()?.next}>
                    <button type="button" class="button small tpane-more" data-ui="threads-older" aria-disabled={list.more().kind === 'loading' ? 'true' : undefined} onClick={() => void older()}>
                        {t('web.threads.older')}
                    </button>
                </Show>
                <Show when={ready() && !ids().length}>
                    <p class="tpane-empty muted" data-ui="channel-empty">
                        {whyNoStart(c()) === null ? t('web.threads.empty') : t('web.threads.empty_reader')}
                    </p>
                </Show>
                <ol class="tmsgs" aria-label={t('web.threads.in', { name: c().name })}>
                    <For each={ids()}>
                        {(id) => (
                            <Show when={props.threads.message(id)}>
                                {(m) => (
                                    <li>
                                        <MessageRow m={m()} me={props.me} threads={props.threads} href={threadPath(c().context_id, c().id, id)} open={props.open === id} />
                                    </li>
                                )}
                            </Show>
                        )}
                    </For>
                </ol>
            </div>
            <Writer
                label={t('web.threads.write', { name: c().name })}
                placeholder={t('web.threads.write', { name: c().name })}
                slot={`thread-channel-${c().id}`}
                me={props.me}
                refusal={whyNoStart(c())}
                send={async (html, media) => {
                    atEnd = true;
                    await props.threads.start(c().id, html, media.map((x) => x.id));
                    return true;
                }}
            />
        </div>
    );
}
