/**
 * An open thread, beside its channel or the list of every group's threads
 * (docs/web-member-threads.md, "A thread"): one message at the head, its own
 * replies under it, oldest first, and the composer that adds one. A reply is
 * a message as any other, so opening its replies shows it at the head of a
 * thread of its own, with the way back up to the one it answers.
 *
 * On show in the tab the reader is looking at, the thread is read, and said
 * so again each time somebody answers in it.
 */
import { createEffect, createSignal, For, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Me } from '../app/api';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { hold } from '../app/realtime';
import { denied } from '../app/session';
import { Icon } from '../frame/icon';
import { Writer } from '../messages/writer';
import { Wait } from '../ui/wait';
import { MessageRow } from './message';
import type { Channel, InPlace, Message } from './model';
import type { Threads } from './store';

type Opened = { kind: 'loading' } | { kind: 'gone' } | { kind: 'failed'; error: unknown } | { kind: 'open'; at: InPlace };

/** Why the viewer can't reply here, in words; null when they can. */
function whyNoReply(channel: Channel | null, head: Message): string | null {
    if (channel?.archived_at) return t('problem.channel_archived');
    if (denied('threads.post') || !channel?.viewer?.can_reply) return t('web.threads.refused.post');
    // What was said is gone, and there is nothing left to answer.
    if (head.message === null) return t('web.threads.refused.deleted');
    return head.message.moderation === 'pending' ? t('problem.message_under_review') : null;
}

/** Where the pane's links lead: the thread is shown beside its channel, or beside the list of every group's threads. */
export type Where = {
    /** A message, at the head of its thread. */
    of: (message: string) => string;
    /** What the thread was opened from, which leads back there where the thread stands in its place; and its name. */
    back: string;
    from: string;
    /** The channel's name under the heading, where it isn't what stands beside the thread. */
    channel?: (c: Channel) => JSX.Element;
};

export type PaneProps = { id: string; channel: Channel | null; me: Me; threads: Threads; where: Where; onRead?: (thread: string) => void };

export function ThreadPane(props: PaneProps): JSX.Element {
    // The view is a message's own: another message is another view (screen.tsx).
    const id = props.id;
    const list = props.threads.repliesTo(id);
    const [opened, setOpened] = createSignal<Opened>({ kind: 'loading' });
    const load = async () => {
        try {
            const at = await props.threads.read(id);
            setOpened(at ? { kind: 'open', at } : { kind: 'gone' });
        } catch (error) {
            setOpened((was) => (was.kind === 'open' ? was : { kind: 'failed', error }));
        }
    };
    const refresh = () => {
        void load();
        void list.refresh();
    };
    refresh();
    const again = () => {
        if (document.visibilityState !== 'visible') return;
        refresh();
        markRead();
    };
    document.addEventListener('visibilitychange', again);
    onCleanup(() => document.removeEventListener('visibilitychange', again));

    // The channel's list has the message already when it was opened from there.
    const head = () => props.threads.message(id);
    const channel = () => {
        const o = opened();
        return props.channel ?? (o.kind === 'open' ? o.at.channel : null);
    };
    const parent = () => head()?.parent_id ?? null;

    /** The message the thread began with: when its last reply came, however deep, is what is read. */
    const root = () => {
        const h = head();
        return h && props.threads.message(h.root_id);
    };
    createEffect(
        () => root()?.id,
        (thread) => (thread === undefined ? undefined : hold({ type: 'thread_message', id: thread, version: props.threads.message(thread)?.version ?? '' })),
    );
    let readTo: string | null = null;
    const markRead = () => {
        const r = root();
        if (!r || document.visibilityState !== 'visible' || readTo === r.active_at) return;
        readTo = r.active_at;
        props.onRead?.(r.id);
        // Not heard: said again when the next reply comes, or the reader comes back.
        props.threads.markRead(r).catch(() => (readTo = null));
    };
    createEffect(() => root()?.active_at, markRead);
    // Opened from its channel, all it needs is here: the composer comes with the message, not after it.
    const writable = () => {
        const kind = opened().kind;
        return kind === 'open' || (kind === 'loading' && props.channel) ? head() : undefined;
    };
    // Not there when it was asked for, or taken away since.
    const gone = () => opened().kind === 'gone' || (opened().kind === 'open' && !head());
    const failure = () => {
        const o = opened();
        return o.kind === 'failed' ? problemText(o.error) : '';
    };
    const ready = () => {
        const s = list.state();
        return s.kind === 'ready' ? s : null;
    };
    const ids = () => ready()?.ids ?? [];
    const repliesFailed = () => {
        const s = list.state();
        const m = list.more();
        return s.kind === 'failed' ? problemText(s.error) : m.kind === 'failed' ? problemText(m.error) : '';
    };

    let scroller: HTMLDivElement | undefined;
    let sent = false;
    createEffect(
        () => ids().at(-1),
        () => {
            if (sent) queueMicrotask(() => scroller && (scroller.scrollTop = scroller.scrollHeight));
            sent = false;
        },
    );

    const [following, setFollowing] = createSignal(false);
    const follow = async (m: Message) => {
        if (following()) return;
        setFollowing(true);
        try {
            await props.threads.follow(m, !m.following);
            notify({ title: t(m.following ? 'web.threads.follow.thread_off' : 'web.threads.follow.thread_on'), kind: 'success' });
        } catch (e) {
            notify({ title: problemText(e), kind: 'error' });
        } finally {
            setFollowing(false);
        }
    };

    return (
        <div class="tpane" data-ui="thread" data-id={id}>
            <header class="tpane-head">
                {/* Beside what it was opened from there is nothing to go back to (threads.css). */}
                <a class="button ghost icon tpane-back" href={props.where.back} data-ui="thread-back" aria-label={props.where.from} title={props.where.from}>
                    <Icon name="arrow-left" />
                </a>
                <div class="tpane-words">
                    <h1>{t('web.threads.thread')}</h1>
                    <Show when={channel() ?? parent()}>
                        <p class="muted">
                            <Show when={parent()} fallback={<Show when={channel()}>{(c) => props.where.channel?.(c()) ?? c().name}</Show>}>
                                {(up) => (
                                    <a href={props.where.of(up())} data-ui="thread-up">
                                        {t('web.threads.up')}
                                    </a>
                                )}
                            </Show>
                        </p>
                    </Show>
                </div>
                <Show when={head()?.message && channel()?.viewer && channel()?.archived_at === null ? head() : undefined}>
                    {(m) => (
                        <button
                            type="button"
                            class="button ghost icon"
                            data-ui="thread-follow"
                            aria-pressed={m().following ? 'true' : 'false'}
                            aria-disabled={following() ? 'true' : undefined}
                            aria-label={t('web.threads.follow.thread')}
                            title={t('web.threads.follow.thread')}
                            onClick={() => void follow(m())}
                        >
                            <Icon name="bell" />
                        </button>
                    )}
                </Show>
            </header>
            <div class="tpane-scroll" data-ui="thread-scroll" ref={(el: HTMLDivElement) => (scroller = el)}>
                <Show when={gone()}>
                    <p class="tpane-empty muted" role="alert" data-ui="thread-gone">
                        {t('web.threads.gone')}
                    </p>
                </Show>
                <Show when={failure()}>
                    <p class="form-error" role="alert">
                        {failure()}
                    </p>
                    <button type="button" class="button small" onClick={refresh}>
                        {t('web.retry')}
                    </button>
                </Show>
                <Show when={!gone()}>
                    <Show
                        when={head()}
                        fallback={
                            <Show when={opened().kind === 'loading'}>
                                <Wait part />
                            </Show>
                        }
                    >
                        {(m) => (
                            <>
                                <MessageRow m={m()} me={props.me} threads={props.threads} href={null} />
                                <p class="tpane-line" data-ui="thread-count">
                                    <span>{m().replies > 0 ? t('web.threads.replies', { count: m().replies }) : t('web.threads.no_replies')}</span>
                                </p>
                                <Show when={list.state().kind === 'loading' && m().replies > 0}>
                                    <Wait part />
                                </Show>
                                <ol class="tmsgs" aria-label={t('web.threads.replies_label')}>
                                    <For each={ids()}>
                                        {(reply) => (
                                            <Show when={props.threads.message(reply)}>
                                                {(r) => (
                                                    <li>
                                                        <MessageRow m={r()} me={props.me} threads={props.threads} href={props.where.of(reply)} />
                                                    </li>
                                                )}
                                            </Show>
                                        )}
                                    </For>
                                </ol>
                                <Show when={repliesFailed()}>
                                    <p class="form-error" role="alert">
                                        {repliesFailed()}
                                    </p>
                                </Show>
                                <Show when={ready()?.next}>
                                    <button type="button" class="button small tpane-more" data-ui="replies-more" aria-disabled={list.more().kind === 'loading' ? 'true' : undefined} onClick={() => void list.readMore()}>
                                        {t('web.threads.more_replies')}
                                    </button>
                                </Show>
                            </>
                        )}
                    </Show>
                </Show>
            </div>
            <Show when={writable()}>
                {(m) => (
                    <Writer
                        label={t('web.threads.reply_label')}
                        placeholder={t('web.threads.reply_label')}
                        slot={`thread-message-${id}`}
                        me={props.me}
                        refusal={whyNoReply(channel(), m())}
                        send={async (html, media) => {
                            await props.threads.reply(id, html, media.map((x) => x.id));
                            sent = true;
                            return true;
                        }}
                    />
                )}
            </Show>
        </div>
    );
}
