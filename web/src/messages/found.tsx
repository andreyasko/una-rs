/**
 * Lists of messages away from their conversation: saved messages (the
 * viewer's, of every conversation at `/messages/saved` or of one in its
 * details) and a conversation's search hits (docs/web-member-messenger.md,
 * "Details", variants 6 and 7). Each row is a link that opens history at
 * the message (`#message-{id}`); a page at a time.
 *
 * Saved messages follow the viewer's other devices: `messages.saved` takes
 * a message out or reads it in at the top. Search hits are kept for the
 * last words asked, so opening one beside the details, which opens the
 * conversation again at it, shows the same hits without asking again.
 */
import { createSignal, For, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { onFrame } from '../app/realtime';
import * as api from './api';
import type { Message } from './model';
import { Face, shortTime, whole } from './parts';

type Phase = 'loading' | 'ready' | 'failed';
export type Found = {
    items: () => Message[];
    more: () => boolean;
    phase: () => Phase;
    error: () => unknown;
    next: () => Promise<void>;
    drop: (id: string) => void;
    /** A message read in from elsewhere, on top: the latest saved first. */
    top: (m: Message) => void;
    /** Reads the first page again, in place of what is shown. */
    again: () => Promise<void>;
};

function list(read: (cursor: string | null) => Promise<{ items: Message[]; next_cursor?: string | null }>, first?: { items: Message[]; cursor: string | null }, kept?: (items: Message[], cursor: string | null) => void): Found {
    let items: Message[] = first?.items ?? [];
    let cursor: string | null = first?.cursor ?? null;
    const [shown, setShown] = createSignal(items);
    const [more, setMore] = createSignal(cursor !== null);
    const [phase, setPhase] = createSignal<Phase>(first ? 'ready' : 'loading');
    const [error, setError] = createSignal<unknown>(null);
    let gone = false;
    /** The last read asked for: an answer to an earlier one, come later, is let go. */
    let round = 0;
    /** Drops and tops since the last read began: its answer, read before them, has them applied again. */
    let since: ((xs: Message[]) => Message[])[] = [];
    onCleanup(() => (gone = true));
    const set = (next: Message[]) => {
        items = next;
        setShown(next);
        kept?.(items, cursor);
    };
    const load = async (from: string | null) => {
        const mine = ++round;
        since = [];
        setPhase('loading');
        try {
            const page = await read(from);
            if (gone || mine !== round) return;
            cursor = page.next_cursor ?? null;
            const have = new Set(from ? items.map((m) => m.id) : []);
            set(since.reduce((xs, change) => change(xs), [...(from ? items : []), ...page.items.filter((m) => !have.has(m.id))]));
            setMore(cursor !== null);
            setPhase('ready');
        } catch (e) {
            if (gone || mine !== round) return;
            setError(e);
            setPhase('failed');
        }
    };
    const change = (f: (xs: Message[]) => Message[]) => {
        since.push(f);
        set(f(items));
    };
    if (!first) queueMicrotask(() => void load(null));
    return {
        items: shown,
        more,
        phase,
        error,
        next: () => (cursor && phase() !== 'loading' ? load(cursor) : Promise.resolve()),
        drop: (id) => change((xs) => xs.filter((m) => m.id !== id)),
        top: (m) => change((xs) => [m, ...xs.filter((x) => x.id !== m.id)]),
        again: () => load(null),
    };
}

/** The viewer's saved messages, all or one conversation's, following `messages.saved` from their other devices. */
export function savedList(conversation?: string): Found {
    const found = list((cursor) => api.saved(cursor, conversation));
    const stop = onFrame((frame) => {
        // The stream (re)started: a save or an unsave from another device while it wasn't live came as no frame here
        // (a page just opened reads the list before its stream starts, after the first paint), so read it again.
        if (frame.type === 'sync' && frame.protocol !== undefined) {
            void found.again();
            return;
        }
        if (frame.type !== 'messages.saved') return;
        const d = (frame.data ?? {}) as { conversation_id?: string; message_id?: string; saved?: boolean };
        if (!d.message_id || (conversation && d.conversation_id !== conversation)) return;
        if (!d.saved) found.drop(d.message_id);
        else if (!found.items().some((m) => m.id === d.message_id))
            void api.message(d.message_id).then(
                (m) => found.top(m),
                () => {},
            );
    });
    onCleanup(stop);
    return found;
}

let lastSearch: { conversation: string; q: string; items: Message[]; cursor: string | null } | null = null;

/** A conversation's messages with the words, newest first; the last asked kept for when the details open again. */
export function searchList(conversation: string, q: string): Found {
    const first = lastSearch && lastSearch.conversation === conversation && lastSearch.q === q ? { items: lastSearch.items, cursor: lastSearch.cursor } : undefined;
    return list((cursor) => api.search(conversation, q, cursor), first, (items, cursor) => (lastSearch = { conversation, q, items, cursor }));
}

/** One message in a list: its author, when, its words, and what the row offers (Unsave). */
export function FoundRow(props: { m: Message; me: string | null; href: string; where?: string | null; onOpen?: (e: MouseEvent) => void; children?: JSX.Element }): JSX.Element {
    const who = () => (props.m.author?.id === props.me ? t('web.messages.you') : (props.m.author?.display_name ?? t('web.messages.someone')));
    return (
        <li class="saved-row" data-ui="found-row" data-id={props.m.id}>
            <a href={props.href} onClick={(e) => props.onOpen?.(e)}>
                <Face p={props.m.author} size="small" />
                <span class="inbox-words">
                    <span class="inbox-top">
                        <span class="inbox-name">{who()}</span>
                        {/* A direct conversation is named by its other member, who may be the author: said once. */}
                        <Show when={props.where && props.where !== props.m.author?.display_name ? props.where : null}>
                            {(where) => (
                                <span class="muted found-where" data-ui="found-where">
                                    {t('web.messages.found_in', { name: where() })}
                                </span>
                            )}
                        </Show>
                        <time class="inbox-time" datetime={props.m.created_at} title={whole(props.m.created_at)}>
                            {shortTime(props.m.created_at)}
                        </time>
                    </span>
                    <span class="found-text">{props.m.deleted ? t('web.messages.deleted') : props.m.text || t('web.messages.attachment')}</span>
                </span>
            </a>
            {props.children}
        </li>
    );
}

/** A list's rows, its "Show more" and what it says when empty or refused. */
export function FoundList(props: { found: Found; empty: string; label: string; row: (m: Message) => JSX.Element }): JSX.Element {
    return (
        <>
            <Show when={props.found.phase() === 'failed'}>
                <p class="form-error" role="alert">
                    {problemText(props.found.error())}
                </p>
            </Show>
            <Show when={props.found.phase() === 'ready' && !props.found.items().length}>
                <p class="muted inbox-empty" data-ui="found-none">
                    {props.empty}
                </p>
            </Show>
            <ul class="saved-list" aria-label={props.label} aria-busy={props.found.phase() === 'loading' ? 'true' : undefined} data-ui="found-list">
                <For each={props.found.items()}>{(m) => props.row(m)}</For>
            </ul>
            <Show when={props.found.more()}>
                <button type="button" class="button wide" data-ui="found-more" aria-busy={props.found.phase() === 'loading' ? 'true' : undefined} onClick={() => void props.found.next()}>
                    {t('web.messages.more')}
                </button>
            </Show>
        </>
    );
}

/** Takes a message out of the viewer's saved ones. */
export function Unsave(props: { m: Message; onDone: () => void }): JSX.Element {
    const [busy, setBusy] = createSignal(false);
    return (
        <button
            type="button"
            class="button ghost icon small found-unsave"
            data-ui="found-unsave"
            aria-label={t('web.messages.unsave')}
            title={t('web.messages.unsave')}
            aria-disabled={busy() ? 'true' : undefined}
            onClick={async () => {
                if (busy()) return;
                setBusy(true);
                try {
                    await api.unsave(props.m.id);
                    props.onDone();
                    notify({ title: t('web.messages.unsaved'), kind: 'success' });
                } catch (e) {
                    notify({ title: problemText(e), kind: 'error' });
                } finally {
                    setBusy(false);
                }
            }}
        >
            <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
                <path d="m19 21-7-4-7 4V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2zM9 10h6" />
            </svg>
        </button>
    );
}
