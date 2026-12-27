/**
 * The comments under an item, for a member: the thread paged as una-rs pages
 * it (oldest first, a page at a time), replies nested under their comment as
 * it nests them (each comment's replies are their own list, opened where the
 * reader asks), and the writes: comment, reply, edit, delete, react, report.
 *
 * - **Writing is optimistic.** A comment shows at once, marked as being
 *   sent; una-rs's answer takes its place. A refusal takes it out, puts the
 *   words back in the box and says why at the box (state.ts).
 * - **Others' comments arrive live without moving the reader.** While the
 *   whole thread is loaded, a change to the item's activity (held on the
 *   realtime socket: its comment count is part of its version) reads the
 *   newest page again. New comments that would land below the fold are put
 *   in at once; ones that would land in view, or while the reader is in the
 *   thread, wait behind a "Show n new comments" button, announced politely.
 *   Without an activity to hold (kinds a feed doesn't show as one), the
 *   thread reads again when the tab comes back.
 * - **Deleting** asks first (ask.tsx); the comment leaves the list and focus
 *   goes to the thread.
 * - **The item's count follows the thread.** A comment sent or deleted here,
 *   or heard of from the stream, has the item's comments counted again
 *   (`GET /content/{id}/social`, or the activity the stream brought), told on
 *   social/bus.ts, where the item's bar hears it: the page's copy of the item
 *   doesn't hear of comments where no activity of it is held.
 * - **A comment named by the address** (`#comment-12`, or `#comment-12-in-7`
 *   for a reply, as a notification links it) is brought into view and
 *   focused once the thread has it, its parent's replies opened first. One
 *   the loaded pages don't have takes the reader to the thread.
 *
 * Bodies are plain text, as the API has them: shown as text, never as HTML.
 */
import { createEffect, createSignal, flush, For, Show, onCleanup } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Problem } from '../app/api';
import { t } from '../app/i18n';
import * as outbox from '../app/outbox';
import { problemText } from '../app/problems';
import { hold, onChange } from '../app/realtime';
import { queue } from '../app/send';
import { useLocation } from '../app/router';
import { activeProfile, can, denied, me } from '../app/session';
import { Byline } from '../blocks/parts';
import { When } from '../member/parts';
import * as api from './api';
import { ItemBar } from './actions';
import { tell } from './bus';
import { appended, commentAt, emptyThread, merged, placeholder, removed, replaced, sending, sent, shown, unsent, type Thread as Level } from './state';
import { fieldWords, refusalWords } from './words';
import './social.css';

type Comment = api.Comment;

let made = 0;

/** Items whose comments are being counted, each with whether to count again once the answer comes. */
const counting = new Map<string, boolean>();
/**
 * Asks the item's comment count again and tells the bus, so its bar follows the thread (`ItemBar`): the page's copy
 * of the item hears of comments only where the stream holds its activity. One read at a time for an item.
 */
function recount(target: string): void {
    if (counting.has(target)) return void counting.set(target, true);
    counting.set(target, false);
    void api
        .summary(target)
        .then(
            (s) => tell({ type: 'counted', item: target, comments: s.stats.comments }),
            () => {},
        )
        .finally(() => {
            const again = counting.get(target);
            counting.delete(target);
            if (again) recount(target);
        });
}

/** One level of the thread: its comments, the box that adds to it, and what has arrived since. */
function createLevel(target: string, parent: () => string | null, first?: api.CommentPage) {
    const [level, setLevel] = createSignal<Level<Comment>>(first ? appended(emptyThread<Comment>(), first, null) : emptyThread<Comment>());
    const [loaded, setLoaded] = createSignal(!!first);
    const [loading, setLoading] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [fresh, setFresh] = createSignal<Comment[]>([]);
    const read = (cursor: string | null) => (parent() ? api.replies(parent()!, cursor) : api.comments(target, cursor));

    const more = async () => {
        if (loading()) return;
        setLoading(true);
        setError(null);
        try {
            const cursor = loaded() ? level().next : null;
            const page = await read(cursor);
            setLevel((now) => appended(now, page, cursor));
            setLoaded(true);
        } catch (e) {
            setError(e);
        } finally {
            setLoading(false);
        }
    };

    /** Reads the newest page again; answers the comments it has that the thread doesn't show. */
    const refresh = async (): Promise<Comment[]> => {
        if (!loaded() || level().next !== null) return [];
        try {
            const page = await read(level().last);
            const result = merged(level(), page);
            setLevel(result.thread);
            return result.fresh;
        } catch {
            return [];
        }
    };

    // A comment is the outbox's until the server has it (docs/web-offline.md, "The outbox"): one made before a
    // reload, offline, or in another tab is in the thread too, marked as waiting, and one discarded leaves it. The
    // server's comment takes its place by the outbox's answer, in its row.
    const path = `/content/${encodeURIComponent(target)}/comments`;
    const ofHere = (e: outbox.Entry) => e.kind === 'comment' && e.path === path && ((e.body as { parent_id?: string | null } | null)?.parent_id ?? null) === parent();
    const placeholderOf = (key: string, body: string, author: api.Profile | null, at: number): Comment => ({
        id: key,
        target_id: target,
        parent_id: parent(),
        depth: 0,
        author,
        body,
        replies: 0,
        pinned: false,
        created_at: new Date(at).toISOString(),
        edited_at: null,
        deleted: false,
        viewer: null,
    });
    createEffect(
        () => outbox.entries().filter(ofHere),
        (mine) => {
            setLevel((l) => {
                let next = l;
                const keys = new Set(mine.map((e) => e.key));
                for (const e of mine) {
                    if (next.entries.some((x) => x.key === e.key)) continue;
                    const meta = (e.meta ?? {}) as { author?: api.Profile | null };
                    next = sending(next, e.key, placeholderOf(e.key, (e.body as { body?: string } | null)?.body ?? '', meta.author ?? null, e.at));
                }
                for (const x of next.entries) if (x.pending && !keys.has(x.key)) next = unsent(next, x.key);
                return next;
            });
        },
    );
    // A comment sent here is heard of twice, by the outbox's answer and by `add`: put in place and counted by whichever
    // comes first. Kept beside the level, which reads back as it was until a change to it settles.
    const placed = new Set<string>();
    const place = (key: string, comment: Comment) => {
        if (placed.has(key)) return;
        placed.add(key);
        setLevel((l) => sent(l, key, comment));
        recount(target);
    };
    const stopAnswers = outbox.onAnswer((a) => {
        if (a.status < 200 || a.status >= 300 || !a.data) return;
        if (level().entries.some((e) => e.pending && e.key === a.key)) place(a.key, a.data as Comment);
    });
    onCleanup(stopAnswers);

    const add = async (body: string, author: api.Profile | null): Promise<Comment> => {
        const q = await queue<Comment>('POST', path, { body, parent_id: parent() }, { meta: { author } });
        const placeholder = placeholderOf(q.key, body, author, Date.now());
        setLevel((l) => (l.entries.some((e) => e.key === q.key) ? l : sending(l, q.key, placeholder)));
        try {
            const first = await q.first;
            if ('queued' in first) return placeholder;
            place(q.key, first.sent);
            return first.sent;
        } catch (e) {
            // Refused at once: the words go back in the box with why, as before, and the outbox forgets it.
            outbox.dismiss(q.key);
            setLevel((l) => unsent(l, q.key));
            throw e;
        }
    };

    return {
        level,
        loaded,
        loading,
        error,
        fresh,
        more,
        add,
        refresh,
        /** A newest page that came another way (the page's copy, from the stream): its comments as a refresh's. */
        take: (page: api.CommentPage): Comment[] => {
            if (!loaded() || level().next !== null) return [];
            const result = merged(level(), page);
            setLevel(result.thread);
            return result.fresh;
        },
        /** New comments found by a refresh: shown now, or kept behind the button. */
        arrived: (comments: Comment[], now: boolean) => {
            if (now) setLevel((l) => shown(l, comments));
            else setFresh((held) => [...held, ...comments.filter((c) => !held.some((h) => h.id === c.id))]);
        },
        showFresh: () => {
            setLevel((l) => shown(l, fresh()));
            setFresh([]);
        },
        replace: (c: Comment) => setLevel((l) => replaced(l, c)),
        remove: (id: string) => setLevel((l) => removed(l, id)),
    };
}

/** The box a comment, a reply or an edit is written in. Ctrl+Enter (⌘ on a Mac) sends. */
function Box(props: {
    label: string;
    submit: string;
    value?: string;
    ui: string;
    autofocus?: boolean;
    hidden?: boolean;
    onSubmit: (body: string) => Promise<unknown>;
    onCancel?: () => void;
    /** Whether something is written in it. */
    onWritten?: (written: boolean) => void;
}): JSX.Element {
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    let area: HTMLTextAreaElement | undefined;
    const id = `box-${++made}`;
    const submit = async () => {
        const body = area?.value.trim() ?? '';
        if (busy() || !area) return;
        if (!body) {
            area.focus();
            return;
        }
        setBusy(true);
        setError(null);
        // The words leave the box as the comment shows in the thread; a refusal brings them back.
        const kept = area.value;
        area.value = '';
        try {
            await props.onSubmit(body);
            props.onWritten?.(!!area.value);
        } catch (e) {
            if (area) {
                area.value = kept;
                area.focus();
            }
            setError(e);
        } finally {
            setBusy(false);
        }
    };
    const fieldError = () => fieldWords(error(), 'body');
    const otherError = () => (error() ? refusalWords(error(), 'body') : '');
    return (
        <form
            class="thread-box"
            data-ui={props.ui}
            hidden={props.hidden}
            onSubmit={(e) => {
                e.preventDefault();
                void submit();
            }}
        >
            <label class="visually-hidden" for={id}>
                {props.label}
            </label>
            <textarea
                ref={(el: HTMLTextAreaElement) => {
                    area = el;
                    el.value = props.value ?? '';
                    if (props.autofocus) queueMicrotask(() => el.focus());
                }}
                id={id}
                class="ui-input"
                rows="3"
                maxlength="10000"
                placeholder={props.label}
                aria-invalid={fieldError() ? 'true' : undefined}
                aria-describedby={fieldError() ? `${id}-error` : undefined}
                onInput={(e) => props.onWritten?.(!!e.currentTarget.value)}
                onKeyDown={(e) => {
                    if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) {
                        e.preventDefault();
                        void submit();
                    } else if (e.key === 'Escape' && props.onCancel) {
                        e.stopPropagation();
                        props.onCancel();
                    }
                }}
            />
            <Show when={fieldError()}>
                {(words) => (
                    <span class="field-error" id={`${id}-error`} role="alert" data-ui="field-error">
                        {words()}
                    </span>
                )}
            </Show>
            <Show when={otherError()}>
                {(words) => (
                    <p class="form-error" role="alert" data-ui="box-error">
                        {words()}
                    </p>
                )}
            </Show>
            <div class="actions">
                <Show when={props.onCancel}>
                    <button type="button" class="button small" onClick={() => props.onCancel?.()}>
                        {t('web.cancel')}
                    </button>
                </Show>
                <button type="submit" class="button small primary" data-ui={`${props.ui}-submit`} aria-disabled={busy() ? 'true' : undefined}>
                    {props.submit}
                </button>
            </div>
        </form>
    );
}

type LevelOf = ReturnType<typeof createLevel>;

/** What a comment not on the server yet says of itself (the outbox's state), with Try again, Send again or Discard. */
function PendingLine(props: { key: string }): JSX.Element {
    const e = () => outbox.entries().find((x) => x.key === props.key);
    const state = () => e()?.state ?? 'sending';
    const words = () => {
        switch (state()) {
            case 'sending':
                return t('web.thread.sending');
            case 'waiting':
                return outbox.waiting() === 'offline' ? t('web.outbox.waiting') : t('web.messages.not_sent');
            case 'sign_in':
                return t('web.outbox.sign_in');
            case 'unsure':
                return t('web.outbox.unsure');
            case 'expired':
                return t('web.outbox.expired');
            case 'refused':
                return problemText(new Problem(e()?.status ?? 0, e()?.code ?? 'internal'));
            case 'void':
                return t('web.outbox.void');
        }
    };
    return (
        <p class={state() === 'refused' || state() === 'void' ? 'form-error small pending-line' : 'muted small pending-line'} role="status" data-ui="comment-pending" data-state={state()}>
            <span>{words()}</span>
            <Show when={state() === 'waiting'}>
                <button type="button" class="button ghost small" data-ui="pending-retry" onClick={() => outbox.retry(props.key)}>
                    {t('web.retry')}
                </button>
            </Show>
            <Show when={state() === 'unsure' || state() === 'expired'}>
                <button type="button" class="button ghost small" data-ui="pending-resend" onClick={() => outbox.retry(props.key)}>
                    {t('web.outbox.send_again')}
                </button>
            </Show>
            <Show when={state() !== 'sending'}>
                <button type="button" class="button ghost small" data-ui="pending-discard" onClick={() => outbox.dismiss(props.key)}>
                    {t('web.compose.discard')}
                </button>
            </Show>
        </p>
    );
}

/** How a comment's replies are opened from outside its row, by the comment's id: an address naming a reply opens them. */
type Openers = Map<string, () => Promise<void>>;

/** One comment, with its own replies under it. */
function Row(props: { comment: Comment; pending: boolean; target: string; within: LevelOf; onRemoved: () => void; refreshers: Set<() => void>; openers: Openers }): JSX.Element {
    const c = () => props.comment;
    const [editing, setEditing] = createSignal(false);
    const [replying, setReplying] = createSignal(false);
    const [open, setOpen] = createSignal(false);
    // The comment's replies are a level of their own, read when first opened or written to.
    const below = createLevel(props.target, () => c().id);
    const again = () => {
        if (below.loaded()) void below.refresh().then((fresh) => below.arrived(fresh, true));
    };
    props.refreshers.add(again);
    const opener = async () => {
        setOpen(true);
        if (!below.loaded()) await below.more();
    };
    // One being sent has its id from the server's answer, in this same row: only then can an address name its replies.
    createEffect(
        () => (props.pending ? null : c().id),
        (id) => {
            if (id === null) return;
            props.openers.set(id, opener);
            return () => {
                if (props.openers.get(id) === opener) props.openers.delete(id);
            };
        },
    );
    onCleanup(() => void props.refreshers.delete(again));
    const own = () => !!c().author && c().author!.id === activeProfile()?.id;
    const toggle = () => {
        const next = !open();
        setOpen(next);
        if (next && !below.loaded()) void below.more();
    };
    /** The reply's box has words in it; they are on their way. */
    const [written, setWritten] = createSignal(false);
    const [sending, setSending] = createSignal(false);
    const closeReply = () => {
        setReplying(false);
        setWritten(false);
    };
    const reply = async (body: string) => {
        setOpen(true);
        // Out of sight as it is sent, not gone: a refusal brings it back with its words and why.
        setSending(true);
        // What is there is read first, so the new reply lands after it.
        try {
            if (!below.loaded() && c().replies > 0) await below.more();
            await below.add(body, activeProfile());
            props.within.replace({ ...c(), replies: c().replies + 1 });
            closeReply();
        } finally {
            setSending(false);
            // Drawn first: words and focus go back into it.
            flush();
        }
    };
    let row: HTMLLIElement | undefined;
    const focusText = () => queueMicrotask(() => row?.querySelector<HTMLElement>(':scope > .thread-comment [data-ui="menu-trigger"]')?.focus());
    return (
        <li id={props.pending ? undefined : `comment-${c().id}`} data-ui="comment" data-id={c().id} data-pending={props.pending ? '' : undefined} aria-busy={props.pending ? 'true' : undefined} ref={(el: HTMLLIElement) => (row = el)}>
            <div class="thread-comment">
                <Byline p={c().author} at={c().created_at} when={<When at={c().created_at} />} />
                <Show
                    when={editing()}
                    fallback={
                        <p class={c().deleted ? 'text muted' : 'text'} data-ui="comment-body">
                            {c().deleted ? t('web.thread.deleted') : c().body}
                            <Show when={c().edited_at}>
                                <small class="muted"> · {t('web.thread.edited')}</small>
                            </Show>
                        </p>
                    }
                >
                    <Box
                        label={t('web.thread.edit')}
                        submit={t('web.save')}
                        value={c().body}
                        ui="comment-edit"
                        autofocus
                        onSubmit={async (body) => {
                            props.within.replace(await api.editComment(c().id, body));
                            setEditing(false);
                            focusText();
                        }}
                        onCancel={() => {
                            setEditing(false);
                            focusText();
                        }}
                    />
                </Show>
                <Show when={props.pending}>
                    <PendingLine key={c().id} />
                </Show>
                <Show when={!props.pending && c().viewer}>
                    {(viewer) => (
                        <ItemBar
                            id={c().id}
                            what="comment"
                            viewer={viewer()}
                            own={own()}
                            onEdit={() => setEditing(true)}
                            remove={() => api.deleteComment(c().id)}
                            onRemoved={() => {
                                // With replies it keeps its place, as una-rs keeps it: no words, nor who wrote them.
                                if (c().replies > 0) {
                                    props.within.replace(placeholder(c()));
                                    // Drawn first: the menu that had focus is gone with it.
                                    flush();
                                    if (row) row.tabIndex = -1;
                                    row?.focus();
                                } else {
                                    props.within.remove(c().id);
                                    props.onRemoved();
                                }
                            }}
                        >
                            <Show when={viewer().can_comment && !denied('social.comment')}>
                                <button type="button" class="button bordered pill mini" data-ui="reply" aria-expanded={replying() ? 'true' : 'false'} onClick={() => (replying() ? closeReply() : setReplying(true))}>
                                    {t('web.thread.reply')}
                                </button>
                            </Show>
                        </ItemBar>
                    )}
                </Show>
                {/* As the thread's own box: comments switched off for the site take it, unless there are words in it to keep. */}
                <Show when={replying() && (!denied('social.comment') || written())}>
                    <Box label={t('web.thread.reply_to', { name: c().author?.display_name ?? '' })} submit={t('web.thread.reply')} ui="reply-box" autofocus hidden={sending()} onWritten={setWritten} onSubmit={reply} onCancel={closeReply} />
                </Show>
            </div>
            <Show when={c().replies > 0 || below.level().entries.length > 0}>
                <button type="button" class="button link thread-toggle" data-ui="replies-toggle" aria-expanded={open() ? 'true' : 'false'} onClick={toggle}>
                    {open() ? t('web.thread.replies.hide') : t('web.thread.replies.show', { count: Math.max(c().replies, below.level().entries.length) })}
                </button>
            </Show>
            <Show when={open()}>
                <List level={below} target={props.target} nested refreshers={props.refreshers} openers={props.openers} onRemoved={() => {
                    const left = Math.max(0, c().replies - 1);
                    // A placeholder goes with its last reply.
                    if (c().deleted && !left) return props.within.remove(c().id), props.onRemoved();
                    props.within.replace({ ...c(), replies: left });
                    props.onRemoved();
                }} />
            </Show>
        </li>
    );
}

function List(props: { level: LevelOf; target: string; nested?: boolean; onRemoved: () => void; refreshers: Set<() => void>; openers: Openers }): JSX.Element {
    return (
        <>
            <ol class={props.nested ? 'comments replies' : 'comments'} data-ui={props.nested ? 'replies' : 'comments'} aria-busy={props.level.loading() ? 'true' : undefined}>
                <For each={props.level.level().entries} keyed={(e) => e.key}>{(e) => <Row comment={e().comment} pending={e().pending} target={props.target} within={props.level} onRemoved={props.onRemoved} refreshers={props.refreshers} openers={props.openers} />}</For>
            </ol>
            <Show when={props.level.error()}>
                <p class="form-error" role="alert">
                    {refusalWords(props.level.error())}
                </p>
            </Show>
            <Show when={props.level.loaded() ? props.level.level().next !== null : props.level.error()}>
                <button type="button" class="button small" data-ui="comments-more" aria-disabled={props.level.loading() ? 'true' : undefined} onClick={() => void props.level.more()}>
                    {props.nested ? t('web.thread.replies.more') : t('web.thread.more')}
                </button>
            </Show>
        </>
    );
}

export function Thread(props: {
    /** The item the comments are on. */
    target: string;
    /** The first page, when the page came with it. */
    first?: api.CommentPage;
    /** Whether the viewer may comment (`viewer.can_comment` of the item); unknown is taken from what they may do on the site. */
    canComment?: boolean;
    /** The activity that shows the item, to hear of new comments, when the page has one. */
    activity?: { id: string; version: string } | null;
    /** The first page as the page's newest copy has it (the stream answered the page anew): its new comments come in as a refresh's. */
    newest?: () => api.CommentPage | undefined;
    title?: string;
}): JSX.Element {
    const top = createLevel(props.target, () => null, props.first);
    if (!props.first) void top.more();
    const refreshers = new Set<() => void>();
    const openers: Openers = new Map();
    const [written, setWritten] = createSignal(false);
    let section: HTMLElement | undefined;
    let end: HTMLDivElement | undefined;

    /** Whether new comments put in at the end now would move what the reader is looking at or writing. */
    const wouldMove = () => {
        if (!end || !section) return false;
        const at = end.getBoundingClientRect().top;
        return (at < window.innerHeight && at > 0) || section.contains(document.activeElement);
    };
    const check = async (counted = false) => {
        // Counted whatever the newest page brings: another's deleted comment brings nothing new.
        if (!counted) recount(props.target);
        const fresh = await top.refresh();
        // Another's comment waits where it would move the reader; the viewer's own, written in another tab, too.
        if (fresh.length) top.arrived(fresh, !wouldMove());
        for (const again of [...refreshers]) again();
    };

    // The activity that shows the item, when the page has one: held, so a comment anywhere (its count is part of the version) is heard.
    const watching = me() ? (props.activity ?? null) : null;
    const release = watching ? hold({ type: 'activity', id: watching.id, version: watching.version }) : undefined;
    const stopChange = onChange((change) => {
        if (change.type !== 'activity' || change.id !== watching?.id || change.gone) return;
        // The activity as it is now carries the item's comment count: no need to ask for it.
        const comments = (change.data as { object?: { stats?: { comments?: number } } } | undefined)?.object?.stats?.comments;
        if (typeof comments === 'number') tell({ type: 'counted', item: props.target, comments });
        void check(typeof comments === 'number');
    });
    const visible = () => {
        if (document.visibilityState === 'visible') void check();
    };
    document.addEventListener('visibilitychange', visible);
    onCleanup(() => {
        release?.();
        stopChange();
        document.removeEventListener('visibilitychange', visible);
    });

    // The page's newer copy (member/page.tsx): what it has that the thread doesn't comes in as a refresh's would.
    createEffect(
        () => props.newest?.(),
        (page) => {
            if (!page || page === props.first) return;
            const fresh = top.take(page);
            if (fresh.length) top.arrived(fresh, !wouldMove());
        },
    );

    /** A comment deleted, or a reply: focus goes to the thread, and the item's count follows. */
    const toThread = () => {
        recount(props.target);
        queueMicrotask(() => section?.focus());
    };

    // The comment the address names: in view and focused once the thread has it, its parent's replies opened first;
    // one the loaded pages lack, the thread. Each fragment once, so the reader's own scrolling isn't undone.
    const where = useLocation();
    let sought = '';
    const frame = () => new Promise<void>((done) => requestAnimationFrame(() => done()));
    const seek = async (hash: string) => {
        const want = commentAt(hash);
        if (!want || !section) return;
        // The rows are drawn and have said how they open.
        await frame();
        if (want.parent && !section.querySelector(`#comment-${want.id}`)) {
            await openers.get(want.parent)?.();
            await frame();
        }
        const row = section.querySelector<HTMLElement>(`#comment-${want.id}`);
        const target = row ?? section;
        if (row) {
            row.tabIndex = -1;
            row.dataset.target = '';
        }
        target.scrollIntoView({ block: row ? 'center' : 'start' });
        target.focus({ preventScroll: true });
    };
    createEffect(
        () => (top.loaded() ? where.hash : ''),
        (hash) => {
            if (!hash || hash === sought) return;
            sought = hash;
            void seek(hash);
        },
    );

    return (
        <div class="comment-thread" data-ui="thread" role="group" tabindex="-1" aria-label={props.title || t('web.thread.title')} ref={(el: HTMLElement) => (section = el)}>
            <Show when={top.loaded() && top.level().entries.length === 0 && !top.fresh().length}>
                <p class="muted" data-ui="thread-empty">
                    {t('web.thread.empty')}
                </p>
            </Show>
            <List level={top} target={props.target} onRemoved={toThread} refreshers={refreshers} openers={openers} />
            <div ref={(el: HTMLDivElement) => (end = el)} role="status" data-ui="thread-live">
                <Show when={top.fresh().length}>
                    <button type="button" class="button small" data-ui="thread-new" onClick={() => top.showFresh()}>
                        {t('web.thread.new', { count: top.fresh().length })}
                    </button>
                </Show>
            </div>
            {/* Comments switched off for the site take an open page's box too, unless there are words in it to keep. */}
            <Show when={((props.canComment ?? can('social.comment')) && !denied('social.comment')) || written()}>
                <Box label={t('web.thread.write')} submit={t('web.thread.send')} ui="comment-box" onWritten={setWritten} onSubmit={(body) => top.add(body, activeProfile())} />
            </Show>
        </div>
    );
}
