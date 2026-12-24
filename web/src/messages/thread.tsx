/**
 * An open conversation (docs/web-member-messenger.md, "The conversation"):
 * its header, its history and the composer under it.
 *
 * - **Where it opens.** At the message the address names (`#message-{id}`),
 *   else at the first unread with the "N new messages" line above it, else
 *   at the end. Older messages load as the top comes within 600 px, and by
 *   the "Show older" button, with the scroll kept so nothing moves; newer
 *   ones the same way at the end when history was opened in the middle.
 *   Scrolled up, "Jump to latest" says how many arrived meanwhile.
 * - **Read.** When the newest message is in view, the tab is shown and the
 *   window has focus, its id is posted (store.ts, at most once a second).
 * - **Seen.** In a direct conversation, "Seen" under the viewer's newest
 *   message the other member has read.
 * - **Live.** Hints for it come through store.ts; a polite live region says
 *   "New message from …" once a burst while focus is in the conversation,
 *   never for the viewer's own. The list itself isn't a live region.
 * - The phone bar gives way to the composer (messages.css,
 *   `body:has([data-ui="thread"])`).
 */
import { createEffect, createMemo, createSignal, flush, For, lazy, Loading, onCleanup, onSettled, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Me } from '../app/api';
import { failed, patient, pressed } from '../app/chunks';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { waiting } from '../app/outbox';
import { problemText } from '../app/problems';
import { useTitle } from '../frame/title';
import { NotFound } from '../pages/not-found';
import { Prompt } from '../ui/dialog';
import { Orb } from '../ui/orb';
import * as api from './api';
import { MessageView, type MessageActions } from './message';
import { cmpId, giveBack, layout, mentionable, others, seenAt, toRead, type Message, type Pending, type Profile } from './model';
import { ContextChip, ConversationFace, dayKey, dayWords, nameOf, refusal } from './parts';
import { detailsPath, inboxPath, type DetailsTab } from './routes';
import { openThread, patchRow } from './store';
import { Writer, type WriterHandle } from './writer';
import { Wait } from '../ui/wait';

const Details = lazy(patient(() => import('./details').then((m) => ({ default: m.Details }))));
const Report = lazy(patient(() => import('../social/ask').then((m) => ({ default: m.Ask }))));
const viewer = pressed(() => import('../member/viewer'));

/** The site's reactions, asked once. */
let reactions: Promise<string[]> | null = null;
const siteReactions = () => (reactions ??= api.reactions().catch((e: unknown) => ((reactions = null), Promise.reject(e))));
const [quick, setQuick] = createSignal<string[]>([]);

export function ThreadView(props: { id: string; at: string | null; me: Me; details: { tab: DetailsTab; q: string } | null }): JSX.Element {
    const thread = openThread(props.id, props.at);
    onCleanup(thread.close);
    if (!quick().length) void siteReactions().then((all) => setQuick(all.slice(0, 3)), () => {});
    const me = () => props.me.active_profile_id;
    const c = thread.conversation;
    const name = () => (c() ? nameOf(c()!, me()) : '');
    useTitle(() => (thread.phase() === 'missing' ? null : c() ? name() : ''));

    let scroller: HTMLDivElement | undefined;
    let writer: WriterHandle | undefined;
    const [nearEnd, setNearEnd] = createSignal(true);
    const [away, setAway] = createSignal(0);
    const [focusIn, setFocusIn] = createSignal(false);
    const [said, setSaid] = createSignal('');
    const [removing, setRemoving] = createSignal<{ m: Message; opener: HTMLElement | null } | null>(null);
    const [reporting, setReporting] = createSignal<{ m: Message; opener: HTMLElement | null } | null>(null);
    const [viewing, setViewing] = createSignal<{ m: Message; start: number } | null>(null);
    const [visible, setVisible] = createSignal(document.visibilityState === 'visible');
    const [focused, setFocused] = createSignal(document.hasFocus());
    const onVisible = () => setVisible(document.visibilityState === 'visible');
    const onFocus = () => setFocused(true);
    const onBlur = () => setFocused(false);
    document.addEventListener('visibilitychange', onVisible);
    addEventListener('focus', onFocus);
    addEventListener('blur', onBlur);
    onCleanup(() => {
        document.removeEventListener('visibilitychange', onVisible);
        removeEventListener('focus', onFocus);
        removeEventListener('blur', onBlur);
    });

    const shown = createMemo(() => thread.messages());
    const places = createMemo(() => layout(shown(), dayKey));
    const seen = createMemo(() => (c() ? seenAt(shown(), c()!, me()) : null));
    const newest = () => {
        const list = shown();
        return list.length ? list[list.length - 1]!.id : null;
    };

    // ---------- Scrolling ----------
    const atBottom = () => !!scroller && scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 80;
    const toBottom = () => scroller && (scroller.scrollTop = scroller.scrollHeight);
    let opened = false;
    /** Older messages above, the scroll kept where it was. */
    const older = async () => {
        if (!scroller) return;
        const before = scroller.scrollHeight - scroller.scrollTop;
        if (!(await thread.loadOlder()) || !scroller) return;
        // Drawn now, then measured: what was in view stays where it was.
        flush();
        scroller.scrollTop = scroller.scrollHeight - before;
    };
    const onScroll = () => {
        if (!scroller) return;
        setNearEnd(atBottom());
        if (atBottom()) setAway(0);
        if (scroller.scrollTop < 600 && thread.hasOlder()) void older();
        if (atBottom() && !thread.atEnd()) void thread.loadNewer();
    };
    // Where it opens, once the first messages are there.
    createEffect(
        () => [thread.phase(), shown().length] as const,
        ([phase]) => {
            if (opened || phase !== 'ready' || !scroller) return;
            opened = true;
            queueMicrotask(() => {
                const target = props.at ?? thread.line();
                const el = target ? document.getElementById(`message-${target}`) : null;
                if (el) {
                    const line = !props.at && document.querySelector<HTMLElement>('[data-ui="new-line"]');
                    (line || el).scrollIntoView({ block: 'start' });
                    if (props.at) {
                        el.dataset.named = '';
                        el.focus({ preventScroll: true });
                    }
                } else toBottom();
                setNearEnd(atBottom());
            });
        },
    );
    // A message that came while the end was in view keeps it in view; otherwise it is counted for Jump to latest.
    let lastNewest: string | null = null;
    createEffect(
        () => [newest(), thread.pending().length] as const,
        ([n]) => {
            if (!opened) {
                lastNewest = n;
                return;
            }
            const grew = n && lastNewest && cmpId(n, lastNewest) > 0;
            lastNewest = n;
            if (nearEnd()) queueMicrotask(toBottom);
            else if (grew) setAway(away() + 1);
        },
    );

    // ---------- Read ----------
    const [inView, setInView] = createSignal(false);
    let watched: Element | null = null;
    const observer = new IntersectionObserver((entries) => {
        for (const e of entries) if (e.target === watched) setInView(e.isIntersecting);
    });
    onCleanup(() => observer.disconnect());
    createEffect(
        () => newest(),
        (n) => {
            queueMicrotask(() => {
                const el = n ? document.getElementById(`message-${n}`) : null;
                if (el === watched) return;
                if (watched) observer.unobserve(watched);
                watched = el;
                setInView(false);
                if (el) observer.observe(el);
            });
        },
    );
    createEffect(
        () => toRead({ newest: thread.atEnd() ? newest() : null, inView: inView(), visible: visible(), focused: focused(), marker: c()?.viewer.last_read_message_id, posted: null }),
        (target) => {
            if (target) thread.read(target);
        },
    );

    // ---------- Announcing ----------
    createEffect(
        () => thread.news(),
        (news) => {
            if (!news || !focusIn()) return;
            const who = c()?.members.find((p) => p.id === news.from)?.display_name ?? t('web.messages.someone');
            setSaid(t('web.messages.new_from', { name: who }));
        },
    );

    // ---------- Actions ----------
    const actions: MessageActions = {
        reply: (m) => writer?.reply(m),
        edit: (m) => writer?.edit(m),
        remove: (m, opener) => setRemoving({ m, opener }),
        react: (m, emoji, mine) => {
            const before = m;
            const reactions = mine
                ? m.reactions.flatMap((r) => (r.emoji === emoji ? (r.count > 1 ? [{ ...r, count: r.count - 1, mine: false }] : []) : [r]))
                : m.reactions.some((r) => r.emoji === emoji)
                  ? m.reactions.map((r) => (r.emoji === emoji ? { ...r, count: r.count + 1, mine: true } : r))
                  : [...m.reactions, { emoji, count: 1, mine: true }];
            thread.replaceMessage({ ...m, reactions });
            (mine ? api.unreact(m.id, emoji) : api.react(m.id, emoji)).catch((e: unknown) => {
                thread.replaceMessage(before);
                notify({ title: problemText(e), kind: 'error' });
            });
        },
        save: (m, saved) => {
            thread.replaceMessage({ ...m, viewer: { ...m.viewer, saved } });
            (saved ? api.save(m.id) : api.unsave(m.id)).then(
                () => notify({ title: t(saved ? 'web.messages.saved' : 'web.messages.unsaved'), kind: 'success' }),
                (e: unknown) => {
                    thread.replaceMessage(m);
                    notify({ title: problemText(e), kind: 'error' });
                },
            );
        },
        report: (m, opener) => setReporting({ m, opener }),
        view: (m, start) => void viewer.get().then(() => setViewing({ m, start }), failed),
    };
    const lastMine = () => {
        const list = shown();
        for (let i = list.length - 1; i >= 0; i--) if (list[i]!.author?.id === me() && list[i]!.viewer.can_edit) return list[i]!;
        return null;
    };
    const authorOf = (m: Message) => (m.author?.id === me() ? t('web.messages.you') : (m.author?.display_name ?? t('web.messages.someone')));
    // Who `@` offers: the conversation's members, every page of them, read once when first asked (a talk has up to 500).
    let everyone: Promise<Profile[]> | null = null;
    const allMembers = async (conv: NonNullable<ReturnType<typeof c>>): Promise<Profile[]> => {
        if (conv.member_count <= conv.members.length) return conv.members;
        const out: Profile[] = [];
        let cursor: string | null = null;
        do {
            const page = await api.members(conv.id, cursor, 100);
            out.push(...page.items.map((x) => x.profile));
            cursor = page.next_cursor ?? null;
        } while (cursor);
        return out;
    };
    const people = async (q: string) => {
        const conv = c();
        if (!conv) return [];
        everyone ??= allMembers(conv).catch((e: unknown) => ((everyone = null), Promise.reject(e)));
        return mentionable(await everyone, q, me());
    };
    const subtitle = () => {
        const conv = c();
        if (!conv) return '';
        const typing = thread.typing();
        if (typing.length) {
            const names = typing.map((id) => conv.members.find((p) => p.id === id)?.display_name ?? t('web.messages.someone'));
            return t('web.messages.typing', { name: names[0]!, count: names.length });
        }
        if (conv.kind === 'direct' && !conv.context) return '';
        return t('web.messages.members', { count: conv.member_count });
    };
    const refused = () => {
        const conv = c();
        if (!conv || conv.viewer.can_send) return null;
        return refusal(conv.viewer.send_refusal, { name: others(conv, me())[0]?.display_name ?? '' });
    };

    onSettled(() => scroller?.addEventListener('scroll', onScroll, { passive: true }));

    return (
        <Show when={thread.phase() !== 'missing'} fallback={<NotFound />}>
            <div
                class="msg-thread"
                data-ui="thread"
                data-id={props.id}
                data-phase={thread.phase()}
                onFocusIn={() => setFocusIn(true)}
                onFocusOut={(e) => setFocusIn(!!(e.relatedTarget instanceof Node && e.currentTarget.contains(e.relatedTarget)))}
            >
                <header class="thread-head" data-ui="thread-head">
                    <a class="button ghost icon thread-back" href={inboxPath()} data-ui="thread-back" aria-label={t('web.messages.back')}>
                        <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
                            <path d="m15 18-6-6 6-6" />
                        </svg>
                    </a>
                    <Show when={c()}>
                        {(conv) => (
                            <>
                                <ConversationFace c={conv()} me={me()} />
                                <div class="thread-words">
                                    <h1 data-ui="thread-name">{name()}</h1>
                                    <p class="thread-sub muted" data-ui="thread-sub" aria-live="off">
                                        <Show when={thread.typing().length > 0}>
                                            <Orb state="composing" size={16} />
                                        </Show>
                                        {subtitle()}
                                    </p>
                                </div>
                                <ContextChip c={conv()} />
                                <a class="button ghost icon" href={detailsPath(props.id, 'search')} data-ui="thread-search" aria-label={t('web.messages.search_here')} title={t('web.messages.search_here')} aria-current={props.details?.tab === 'search' ? 'page' : undefined}>
                                    <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
                                        <circle cx="11" cy="11" r="7" />
                                        <path d="m20 20-3.5-3.5" />
                                    </svg>
                                </a>
                                <a class="button ghost icon" href={detailsPath(props.id)} data-ui="thread-details" aria-label={t('web.messages.details')} title={t('web.messages.details')} aria-current={props.details && props.details.tab !== 'search' ? 'page' : undefined}>
                                    <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
                                        <circle cx="12" cy="12" r="10" />
                                        <path d="M12 16v-4M12 8h.01" />
                                    </svg>
                                </a>
                            </>
                        )}
                    </Show>
                </header>
                <div class="thread-body">
                    <div class="thread-scroll" data-ui="thread-scroll" ref={(el: HTMLDivElement) => (scroller = el)}>
                        <Show when={thread.phase() === 'failed'}>
                            <div class="thread-failed">
                                <p class="form-error" role="alert">
                                    {problemText(thread.error())}
                                </p>
                            </div>
                        </Show>
                        <Show when={thread.hasOlder()}>
                            <button type="button" class="button small thread-older" data-ui="thread-older" onClick={() => void older()}>
                                {t('web.messages.older')}
                            </button>
                        </Show>
                        <ol class="thread-list" data-ui="thread-list" aria-label={t('web.messages.history')} aria-busy={thread.phase() === 'loading' ? 'true' : undefined}>
                            {/* Keyed by id: a message edited or reacted to is the same element, so focus and its menu stay. */}
                            <For each={shown()} keyed={(m: Message) => m.id}>
                                {(m, i) => (
                                    <li class="thread-item" data-mine={m().author?.id === me() ? '' : undefined}>
                                        <Show when={places()[i()]?.day}>
                                            <p class="thread-day" data-ui="day-divider">
                                                <span>{dayWords(m().created_at)}</span>
                                            </p>
                                        </Show>
                                        <Show when={thread.line() === m().id}>
                                            <p class="thread-line" data-ui="new-line">
                                                <span>{t('web.messages.new_line', { count: shown().filter((x) => cmpId(x.id, m().id) >= 0 && x.author?.id !== me()).length })}</span>
                                            </p>
                                        </Show>
                                        <MessageView m={m()} c={c()!} me={me()} first={places()[i()]?.first ?? true} seen={seen() === m().id} quick={quick()} reactions={siteReactions} actions={actions} />
                                    </li>
                                )}
                            </For>
                            {/* Once the history is in: drawn before it, they would be pushed up by it as it comes (a page opened offline, whose history the store answers a moment after). */}
                            <For each={thread.phase() === 'loading' ? [] : thread.pending()}>
                                {(p) => (
                                    <PendingView
                                        p={p}
                                        retry={() => thread.retry(p.key)}
                                        discard={() => thread.discard(p.key)}
                                        edit={() => {
                                            thread.discard(p.key);
                                            writer?.restore(giveBack(p));
                                        }}
                                    />
                                )}
                            </For>
                        </ol>
                        <Show when={!thread.atEnd()}>
                            <button type="button" class="button small thread-newer" data-ui="thread-newer" onClick={() => void thread.loadNewer()}>
                                {t('web.messages.newer')}
                            </button>
                        </Show>
                    </div>
                    <Show when={(!nearEnd() && away() > 0) || (!thread.atEnd() && thread.arrived() > 0)}>
                        <button
                            type="button"
                            class="button small thread-jump"
                            data-ui="thread-jump"
                            onClick={async () => {
                                try {
                                    if (!thread.atEnd()) await thread.latest();
                                } catch (e) {
                                    return notify({ title: problemText(e), kind: 'error' });
                                }
                                setAway(0);
                                queueMicrotask(toBottom);
                            }}
                        >
                            {t('web.messages.jump', { count: Math.max(away(), thread.arrived()) })}
                        </button>
                    </Show>
                    <div class="visually-hidden" aria-live="polite" data-ui="thread-said">
                        {said()}
                    </div>
                    <Show when={c()}>
                        <Writer
                            label={t('web.messages.write_label', { name: name() })}
                            placeholder={t('web.messages.write', { name: name() })}
                            slot={`message-${props.id}`}
                            me={props.me}
                            refusal={refused()}
                            people={people}
                            send={(html, media, replyTo) => {
                                thread.write(html, media, replyTo);
                                queueMicrotask(toBottom);
                            }}
                            save={async (m, html) => {
                                const edited = await api.edit(m.id, html);
                                thread.replaceMessage(edited);
                            }}
                            last={lastMine}
                            typing={() => api.typing(props.id)}
                            handle={(h) => (writer = h)}
                            nameOf={authorOf}
                        />
                    </Show>
                </div>
                <Show when={props.details && c()}>
                    {(conv) => (
                        <Loading fallback={<aside class="thread-details"><Wait part /></aside>}>
                            <Details
                                c={conv()}
                                me={props.me}
                                tab={props.details?.tab ?? 'about'}
                                q={props.details?.q ?? ''}
                                onChanged={(next) => {
                                    thread.conversationChanged(next);
                                    patchRow(next);
                                }}
                            />
                        </Loading>
                    )}
                </Show>
                <Show when={reporting()}>
                    {(r) => (
                        <Loading>
                            <Report kind="report" what="comment" id={r().m.id} subject={{ type: 'message', id: r().m.id }} opener={r().opener} onClosed={() => setReporting(null)} />
                        </Loading>
                    )}
                </Show>
                <Show when={viewing() && viewer.mod()}>
                    {(mod) => {
                        const View = mod().Viewer;
                        const v = viewing()!;
                        const pictures = v.m.media.filter((x) => x.kind === 'image');
                        return <View media={pictures} start={v.start} alt="" onClose={() => setViewing(null)} />;
                    }}
                </Show>
                <Show when={removing()}>
                    {(r) => (
                        <RemoveMessage
                            m={r().m}
                            opener={r().opener}
                            onClosed={() => setRemoving(null)}
                            onRemoved={() => {
                                thread.markDeleted(r().m.id);
                                writer?.focus();
                            }}
                        />
                    )}
                </Show>
            </div>
        </Show>
    );
}

/** What a message on its way says of itself: sending, waiting, or why not. */
function pendingWords(p: Pending): string {
    switch (p.state) {
        case 'sending':
            return t('web.messages.sending');
        case 'failed':
            return waiting() === 'offline' ? t('web.outbox.waiting') : t('web.messages.not_sent');
        case 'sign_in':
            return t('web.outbox.sign_in');
        case 'unsure':
            return t('web.outbox.unsure');
        case 'expired':
            return t('web.outbox.expired');
        case 'refused':
            return refusal(p.code);
        case 'void':
            return t('web.outbox.void');
    }
}

/**
 * A message on its way (the outbox's, app/outbox.ts): "Sending", or why not, with Try again (not sent yet: it also
 * goes by itself), Send again (it may have gone, or is a week old: only the member says), Edit (refused) and Discard.
 */
function PendingView(props: { p: Pending; retry: () => void; discard: () => void; edit: () => void }): JSX.Element {
    return (
        <li class="thread-item" data-mine="">
            <article class="msg" data-ui="message-pending" data-state={props.p.state} data-mine="">
                <div class="msg-column">
                    <div class="msg-bubble">
                        <div class="msg-body body" ref={(el: HTMLDivElement) => (el.textContent = new DOMParser().parseFromString(props.p.text, 'text/html').body.textContent ?? '')} />
                        <Show when={props.p.media.length}>
                            <p class="muted">{t('web.messages.attachments', { count: props.p.media.length })}</p>
                        </Show>
                        <span class="msg-meta">
                            <Show when={props.p.state === 'sending'} fallback={<span class="msg-failed">{pendingWords(props.p)}</span>}>
                                <span data-ui="message-sending">{t('web.messages.sending')}</span>
                            </Show>
                        </span>
                    </div>
                    <Show when={props.p.state !== 'sending'}>
                        <div class="msg-pending-actions" data-ui="message-failed">
                            <Show when={props.p.state === 'failed'}>
                                <button type="button" class="button small" data-ui="message-retry" onClick={props.retry}>
                                    {t('web.retry')}
                                </button>
                            </Show>
                            <Show when={props.p.state === 'unsure' || props.p.state === 'expired'}>
                                <button type="button" class="button small" data-ui="message-resend" onClick={props.retry}>
                                    {t('web.outbox.send_again')}
                                </button>
                            </Show>
                            <Show when={props.p.state === 'refused'}>
                                <button type="button" class="button small" data-ui="message-edit-refused" onClick={props.edit}>
                                    {t('web.messages.edit')}
                                </button>
                            </Show>
                            <button type="button" class="button small" data-ui="message-discard" onClick={props.discard}>
                                {t('web.compose.discard')}
                            </button>
                        </div>
                    </Show>
                </div>
            </article>
        </li>
    );
}

/** "Delete this message?", which can't be undone. */
function RemoveMessage(props: { m: Message; opener: HTMLElement | null; onClosed: () => void; onRemoved: () => void }): JSX.Element {
    const [open, setOpen] = createSignal(true);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    let removed = false;
    const run = async () => {
        if (busy()) return;
        setBusy(true);
        setError(null);
        try {
            await api.remove(props.m.id);
            removed = true;
            setOpen(false);
        } catch (e) {
            setError(e);
        } finally {
            setBusy(false);
        }
    };
    return (
        <Prompt
            open={open()}
            title={t('web.messages.delete_title')}
            description={t('web.messages.delete_text')}
            closeLabel={t('web.close')}
            finalFocus={props.opener}
            initialFocus='[data-ui="remove-cancel"]'
            // Escape and the close icon give up; focus moving out as the message's menu gives it back doesn't.
            onDismiss={(reason) => (reason === 'escape' || reason === 'close') && setOpen(false)}
            onSettled={(isOpen) => {
                if (isOpen) return;
                props.onClosed();
                if (removed) props.onRemoved();
            }}
        >
            <Show when={error()}>
                <p class="form-error" role="alert">
                    {problemText(error())}
                </p>
            </Show>
            <div class="actions">
                <button type="button" class="button" data-ui="remove-cancel" onClick={() => setOpen(false)}>
                    {t('web.cancel')}
                </button>
                <button type="button" class="button danger" data-ui="remove-confirm" aria-disabled={busy() ? 'true' : undefined} onClick={() => void run()}>
                    {t('web.messages.delete')}
                </button>
            </div>
        </Prompt>
    );
}
