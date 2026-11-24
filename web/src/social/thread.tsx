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
 * - **A comment named by the address** (`#comment-12`, or `#comment-12-in-7`
 *   for a reply, as a notification links it) is brought into view and
 *   focused once the thread has it, its parent's replies opened first. One
 *   the loaded pages don't have takes the reader to the thread.
 *
 * Bodies are plain text, as the API has them: shown as text, never as HTML.
 */
import { createEffect, createSignal, For, Show, onCleanup } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { hold, onChange } from '../app/realtime';
import { useLocation } from '../app/router';
import { activeProfile, me } from '../app/session';
import { Byline } from '../blocks/parts';
import * as api from './api';
import { ItemBar } from './actions';
import { appended, commentAt, emptyThread, merged, removed, replaced, sending, sent, shown, unsent, type Thread as Level } from './state';
import { fieldWords, refusalWords } from './words';
import './social.css';

type Comment = api.Comment;

let made = 0;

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

    const add = async (body: string, author: api.Profile | null): Promise<Comment> => {
        const key = `sending-${++made}`;
        const now = new Date().toISOString();
        const placeholder: Comment = { id: key, target_id: target, parent_id: parent(), depth: 0, author, body, replies: 0, pinned: false, created_at: now, edited_at: null, deleted: false, viewer: null };
        setLevel((l) => sending(l, key, placeholder));
        try {
            const comment = await api.createComment(target, body, parent());
            setLevel((l) => sent(l, key, comment));
            return comment;
        } catch (e) {
            setLevel((l) => unsent(l, key));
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
    onSubmit: (body: string) => Promise<unknown>;
    onCancel?: () => void;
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

/** One comment, with its own replies under it. */
/** How a comment's replies are opened from outside its row, by the comment's id: an address naming a reply opens them. */
type Openers = Map<string, () => Promise<void>>;

function Row(props: { comment: Comment; pending: boolean; target: string; within: LevelOf; onRemoved: () => void; refreshers: Set<() => void>; openers: Openers }): JSX.Element {
    const c = () => props.comment;
    const [editing, setEditing] = createSignal(false);
    const [replying, setReplying] = createSignal(false);
    const [open, setOpen] = createSignal(false);
    // The comment's replies are a level of their own, read when first opened or written to.
    const below = createLevel(props.target, () => c().id);
    const replies = () => below;
    const again = () => {
        if (below.loaded()) void below.refresh().then((fresh) => below.arrived(fresh, true));
    };
    props.refreshers.add(again);
    const opener = async () => {
        setOpen(true);
        if (!below.loaded()) await below.more();
    };
    if (!props.pending) props.openers.set(c().id, opener);
    onCleanup(() => {
        props.refreshers.delete(again);
        if (props.openers.get(c().id) === opener) props.openers.delete(c().id);
    });
    const own = () => !!c().author && c().author!.id === activeProfile()?.id;
    const toggle = () => {
        const next = !open();
        setOpen(next);
        if (next && !replies().loaded()) void replies().more();
    };
    const reply = async (body: string) => {
        const level = replies();
        setOpen(true);
        setReplying(false);
        // What is there is read first, so the new reply lands after it.
        if (!level.loaded() && c().replies > 0) await level.more();
        try {
            await level.add(body, activeProfile());
            props.within.replace({ ...c(), replies: c().replies + 1 });
        } catch (e) {
            setReplying(true);
            throw e;
        }
    };
    let row: HTMLLIElement | undefined;
    const focusText = () => queueMicrotask(() => row?.querySelector<HTMLElement>(':scope > .thread-comment [data-ui="menu-trigger"]')?.focus());
    return (
        <li id={props.pending ? undefined : `comment-${c().id}`} data-ui="comment" data-id={c().id} data-pending={props.pending ? '' : undefined} aria-busy={props.pending ? 'true' : undefined} ref={(el: HTMLLIElement) => (row = el)}>
            <div class="thread-comment">
                <Byline p={c().author} at={c().created_at} />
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
                    <p class="muted small" role="status">
                        {t('web.thread.sending')}
                    </p>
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
                                props.within.remove(c().id);
                                props.onRemoved();
                            }}
                        >
                            <Show when={viewer().can_comment}>
                                <button type="button" class="button ghost small" data-ui="reply" aria-expanded={replying() ? 'true' : 'false'} onClick={() => setReplying(!replying())}>
                                    {t('web.thread.reply')}
                                </button>
                            </Show>
                        </ItemBar>
                    )}
                </Show>
                <Show when={replying()}>
                    <Box label={t('web.thread.reply_to', { name: c().author?.display_name ?? '' })} submit={t('web.thread.reply')} ui="reply-box" autofocus onSubmit={reply} onCancel={() => setReplying(false)} />
                </Show>
            </div>
            <Show when={c().replies > 0 || replies().level().entries.length > 0}>
                <button type="button" class="button link thread-toggle" data-ui="replies-toggle" aria-expanded={open() ? 'true' : 'false'} onClick={toggle}>
                    {open() ? t('web.thread.replies.hide') : t('web.thread.replies.show', { count: Math.max(c().replies, replies().level().entries.length) })}
                </button>
            </Show>
            <Show when={open()}>
                <List level={replies()} target={props.target} nested refreshers={props.refreshers} openers={props.openers} onRemoved={() => {
                    props.within.replace({ ...c(), replies: Math.max(0, c().replies - 1) });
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
    /** Whether the viewer may comment (`viewer.can_comment` of the item); unknown is taken as yes, and una-rs says if not. */
    canComment?: boolean;
    /** The activity that shows the item, to hear of new comments, when the page has one. */
    activity?: { id: string; version: string } | null;
    title?: string;
}): JSX.Element {
    const top = createLevel(props.target, () => null, props.first);
    if (!props.first) void top.more();
    const refreshers = new Set<() => void>();
    const openers: Openers = new Map();
    let section: HTMLElement | undefined;
    let end: HTMLDivElement | undefined;

    /** Whether new comments put in at the end now would move what the reader is looking at or writing. */
    const wouldMove = () => {
        if (!end || !section) return false;
        const at = end.getBoundingClientRect().top;
        return (at < window.innerHeight && at > 0) || section.contains(document.activeElement);
    };
    const check = async () => {
        const fresh = await top.refresh();
        // Another's comment waits where it would move the reader; the viewer's own, written in another tab, too.
        if (fresh.length) top.arrived(fresh, !wouldMove());
        for (const again of [...refreshers]) again();
    };

    // The activity that shows the item, when the page has one: held, so a comment anywhere (its count is part of the version) is heard.
    const watching = me() ? (props.activity ?? null) : null;
    const release = watching ? hold({ type: 'activity', id: watching.id, version: watching.version }) : undefined;
    const stopChange = onChange((change) => {
        if (change.type === 'activity' && change.id === watching?.id && !change.gone) void check();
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

    const toThread = () => queueMicrotask(() => section?.focus());

    // The comment the address names: in view and focused once the thread has it, its parent's replies opened first;
    // one the loaded pages lack, the thread. Each fragment once, so the reader's own scrolling isn't undone.
    const where = useLocation();
    let sought = '';
    const frame = () => new Promise<void>((done) => requestAnimationFrame(() => done()));
    const seek = async (hash: string) => {
        const want = commentAt(hash);
        if (!want || !section) return;
        if (want.parent && !section.querySelector(`#comment-${want.id}`)) await openers.get(want.parent)?.();
        await frame();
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
        <div class="thread" data-ui="thread" role="group" tabindex="-1" aria-label={props.title || t('web.thread.title')} ref={(el: HTMLElement) => (section = el)}>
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
            <Show when={props.canComment ?? true}>
                <Box label={t('web.thread.write')} submit={t('web.thread.send')} ui="comment-box" onSubmit={(body) => top.add(body, activeProfile())} />
            </Show>
        </div>
    );
}
