/**
 * One message as a bubble (docs/web-member-messenger.md, "The
 * conversation"): mine at the inline end, others' at the inline start with
 * the author's picture and name on the first of a run in groups and talks.
 * A reply shows what it answers, a link that opens history at it; a deleted
 * one stays as "Message deleted"; an edited one says so. Mentions link to
 * the profile, the viewer's own marked. Pictures in a grid, video and sound
 * with the browser's controls, other files as links with their size.
 * Reactions under it are toggles with their counts.
 *
 * Each message is an `article` named by its author and time; its actions
 * are a toolbar shown on hover or focus (three quick reactions, Reply and
 * More), so they are reached by Tab from it; on touch a tap shows them and a
 * long press opens More. Pictures open in the item view's media viewer.
 *
 * The only markup taken from the API is `body_html`, which una-rs
 * sanitized; mentions are linked by walking its text, never by markup.
 */
import { createEffect, createSignal, For, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { copyLink, copyText } from '../app/copy';
import { can } from '../app/session';
import { t } from '../app/i18n';
import { fileSize, mediaUrl } from '../member/model';
import { Menu, type MenuEntry } from '../ui/menu';
import type { Conversation, Message } from './model';
import { clock, Face, profilePath, whole } from './parts';
import { conversationPath } from './routes';

export type MessageActions = {
    reply: (m: Message) => void;
    edit: (m: Message) => void;
    remove: (m: Message, opener: HTMLElement | null) => void;
    react: (m: Message, emoji: string, mine: boolean) => void;
    save: (m: Message, saved: boolean) => void;
    report: (m: Message, opener: HTMLElement | null) => void;
    /** Opens the media viewer at a picture. */
    view: (m: Message, start: number) => void;
};

/** How long a finger rests on a message to open its menu. */
const LONG_PRESS_MS = 500;

/** Links each `@text` the message mentions to the profile, in the body's text nodes: no markup is made from text. */
function linkMentions(root: HTMLElement, m: Message, me: string | null) {
    if (!m.mentions.length) return;
    const by = new Map(m.mentions.map((x) => [x.text.toLowerCase(), x.profile_id]));
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    const nodes: Text[] = [];
    while (walker.nextNode()) nodes.push(walker.currentNode as Text);
    for (const node of nodes) {
        if (node.parentElement?.closest('a')) continue;
        const text = node.nodeValue ?? '';
        const re = /@([\p{L}\p{N}_.-]+)/gu;
        let last = 0;
        const parts: Node[] = [];
        for (let found = re.exec(text); found; found = re.exec(text)) {
            const profile = by.get(found[1]!.toLowerCase());
            if (!profile) continue;
            parts.push(document.createTextNode(text.slice(last, found.index)));
            const a = document.createElement('a');
            a.href = profilePath({ id: profile });
            a.className = profile === me ? 'mention me' : 'mention';
            a.textContent = found[0];
            parts.push(a);
            last = found.index + found[0].length;
        }
        if (!parts.length) continue;
        parts.push(document.createTextNode(text.slice(last)));
        node.replaceWith(...parts);
    }
}

export function MessageView(props: {
    m: Message;
    c: Conversation;
    me: string | null;
    first: boolean;
    seen: boolean;
    quick: string[];
    reactions: () => Promise<string[]>;
    actions: MessageActions;
}): JSX.Element {
    const m = () => props.m;
    const mine = () => m().author?.id === props.me;
    const group = () => props.c.kind !== 'direct' || !!props.c.context;
    const authorName = () => m().author?.display_name ?? t('web.messages.someone');
    const [picking, setPicking] = createSignal<string[] | null>(null);
    const replyAuthor = () => {
        const r = m().reply_to;
        if (!r?.author_id) return t('web.messages.someone');
        if (r.author_id === props.me) return t('web.messages.you');
        return props.c.members.find((p) => p.id === r.author_id)?.display_name ?? t('web.messages.someone');
    };
    const entries = (): MenuEntry[] => {
        const out: MenuEntry[] = [];
        if (can('messages.react')) out.push({ kind: 'action', value: 'react', label: t('web.messages.react') });
        out.push({ kind: 'action', value: 'reply', label: t('web.messages.reply') });
        if (m().viewer.can_edit) out.push({ kind: 'action', value: 'edit', label: t('web.messages.edit') });
        out.push({ kind: 'action', value: m().viewer.saved ? 'unsave' : 'save', label: t(m().viewer.saved ? 'web.messages.unsave' : 'web.messages.save') });
        if (m().text) out.push({ kind: 'action', value: 'copy', label: t('web.messages.copy') });
        out.push({ kind: 'action', value: 'link', label: t('web.messages.copy_link') });
        if (!mine() && m().author && can('social.report')) out.push({ kind: 'action', value: 'report', label: t('web.messages.report') });
        if (m().viewer.can_delete) out.push({ kind: 'separator' }, { kind: 'action', value: 'delete', label: t('web.messages.delete'), destructive: true });
        return out;
    };
    let article: HTMLElement | undefined;
    let body: HTMLDivElement | undefined;
    // The body as una-rs sanitized it, again when it is edited; mentions linked in its text.
    createEffect(
        () => [m().body_html, m().mentions] as const,
        () => {
            if (!body) return;
            body.innerHTML = m().body_html;
            linkMentions(body, m(), props.me);
        },
    );
    const act = async (value: string) => {
        const x = m();
        if (value === 'react') setPicking(await props.reactions().catch(() => props.quick));
        else if (value === 'reply') props.actions.reply(x);
        else if (value === 'edit') props.actions.edit(x);
        else if (value === 'save' || value === 'unsave') props.actions.save(x, value === 'save');
        else if (value === 'copy') await copyText(x.text, t('web.groups.copied'), t('web.problem.unknown', { code: 'clipboard' }));
        else if (value === 'link') await copyLink(location.origin + conversationPath(x.conversation_id, x.id));
        // Once the menu has closed and given focus back to its button, which the question then returns to.
        else if (value === 'delete') setTimeout(() => props.actions.remove(x, trigger()), 0);
        else if (value === 'report') setTimeout(() => props.actions.report(x, trigger()), 0);
    };
    const trigger = () => article?.querySelector<HTMLElement>('[data-ui="menu-trigger"]') ?? null;

    // ---------- A long press on touch opens the menu ----------
    let press: { timer: ReturnType<typeof setTimeout>; x: number; y: number } | null = null;
    let pressed = false;
    const cancelPress = () => {
        if (press) clearTimeout(press.timer);
        press = null;
    };
    const onPointerDown = (e: PointerEvent) => {
        if (e.pointerType !== 'touch' || m().deleted || (e.target as Element).closest('a, button, video, audio')) return;
        cancelPress();
        pressed = false;
        press = {
            x: e.clientX,
            y: e.clientY,
            timer: setTimeout(() => {
                press = null;
                pressed = true;
                // Shown first (the toolbar shows while the message has focus), so the menu opens beside it.
                article?.focus({ preventScroll: true });
                setTimeout(() => trigger()?.click(), 0);
            }, LONG_PRESS_MS),
        };
    };
    onCleanup(cancelPress);
    const onPointerMove = (e: PointerEvent) => {
        if (press && Math.hypot(e.clientX - press.x, e.clientY - press.y) > 10) cancelPress();
    };
    const images = () => m().media.filter((x) => x.kind === 'image');
    const files = () => m().media.filter((x) => x.kind !== 'image');
    return (
        <article
            id={`message-${m().id}`}
            class="msg"
            data-ui="message"
            data-id={m().id}
            data-mine={mine() ? '' : undefined}
            data-first={props.first ? '' : undefined}
            data-deleted={m().deleted ? '' : undefined}
            aria-label={`${mine() ? t('web.messages.you') : authorName()}, ${whole(m().created_at)}`}
            tabindex="-1"
            ref={(el: HTMLElement) => (article = el)}
            onPointerDown={onPointerDown}
            onPointerMove={onPointerMove}
            onPointerUp={cancelPress}
            onPointerCancel={cancelPress}
            // The browser's own menu for a long press would cover the message's.
            onContextMenu={(e) => {
                if (pressed || press) {
                    e.preventDefault();
                    cancelPress();
                }
            }}
        >
            <Show when={!mine() && group() && props.first}>
                <a class="msg-author" href={m().author ? profilePath(m().author!) : undefined} tabindex="-1" aria-hidden="true">
                    <Face p={m().author} size="small" />
                </a>
            </Show>
            <div class="msg-column">
                <Show when={!mine() && group() && props.first}>
                    <span class="msg-name">{authorName()}</span>
                </Show>
                <div class="msg-bubble">
                    <Show when={m().reply_to}>
                        {(r) => (
                            <a class="msg-reply" data-ui="message-reply" href={conversationPath(m().conversation_id, r().id)}>
                                <span class="msg-reply-who">{replyAuthor()}</span>
                                <span class="msg-reply-text">{r().text || t('web.messages.deleted')}</span>
                            </a>
                        )}
                    </Show>
                    <Show when={!m().deleted} fallback={<p class="msg-gone" data-ui="message-deleted">{t('web.messages.deleted')}</p>}>
                        <Show when={m().body_html}>
                            <div class="msg-body body prose" data-ui="message-body" ref={(el: HTMLDivElement) => (body = el)} />
                        </Show>
                        <Show when={images().length}>
                            <div class="msg-images" data-count={Math.min(images().length, 4)}>
                                <For each={images()}>
                                    {(x, i) => (
                                        <a
                                            href={x.url}
                                            target="_blank"
                                            rel="noopener"
                                            class="msg-image"
                                            data-ui="message-image"
                                            aria-label={t('web.media.open', { which: x.original_name || t('web.media.nth', { n: i() + 1, of: images().length }) })}
                                            onClick={(e) => {
                                                if (e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
                                                e.preventDefault();
                                                props.actions.view(m(), i());
                                            }}
                                        >
                                            <img src={mediaUrl(x, 'medium')} alt={x.original_name} loading="lazy" width={x.width ?? undefined} height={x.height ?? undefined} />
                                        </a>
                                    )}
                                </For>
                            </div>
                        </Show>
                        <For each={files()}>
                            {(x) =>
                                x.kind === 'video' ? (
                                    <video class="msg-video" src={mediaUrl(x, 'mp4') || x.url} poster={mediaUrl(x, 'poster') || undefined} controls preload="metadata" />
                                ) : x.kind === 'audio' ? (
                                    <audio class="msg-audio" src={x.url} controls preload="metadata" />
                                ) : (
                                    <a class="msg-file" href={x.download_url} download={x.original_name}>
                                        {x.original_name} <small>{t(`web.size.${fileSize(x.size)[1]}`, { n: fileSize(x.size)[0] })}</small>
                                    </a>
                                )
                            }
                        </For>
                    </Show>
                    <span class="msg-meta">
                        <Show when={m().edited_at}>
                            <span class="msg-edited" title={whole(m().edited_at!)} data-ui="message-edited">
                                {t('web.messages.edited')}
                            </span>
                        </Show>
                        <time datetime={m().created_at} title={whole(m().created_at)}>
                            {clock(m().created_at)}
                        </time>
                    </span>
                </div>
                <Show when={m().reactions.length && !m().deleted}>
                    <div class="msg-reactions" data-ui="message-reactions">
                        <For each={m().reactions}>
                            {(r) => (
                                <button
                                    type="button"
                                    class="button chip msg-reaction"
                                    data-ui="message-reaction"
                                    data-emoji={r.emoji}
                                    aria-pressed={r.mine ? 'true' : 'false'}
                                    aria-label={t('web.messages.reaction', { emoji: r.emoji, count: r.count })}
                                    aria-disabled={r.mine || can('messages.react') ? undefined : 'true'}
                                    onClick={() => (r.mine || can('messages.react')) && props.actions.react(m(), r.emoji, r.mine)}
                                >
                                    <span aria-hidden="true">{r.emoji}</span> <span aria-hidden="true">{r.count}</span>
                                </button>
                            )}
                        </For>
                    </div>
                </Show>
                <Show when={picking()}>
                    {(all) => (
                        <div class="msg-picker" role="group" aria-label={t('web.messages.react')} data-ui="message-picker">
                            <For each={all()}>
                                {(emoji) => (
                                    <button
                                        type="button"
                                        class="button ghost icon small"
                                        data-emoji={emoji}
                                        onClick={() => {
                                            setPicking(null);
                                            const had = m().reactions.find((r) => r.emoji === emoji);
                                            props.actions.react(m(), emoji, !!had?.mine);
                                        }}
                                    >
                                        {emoji}
                                    </button>
                                )}
                            </For>
                            <button type="button" class="button small" onClick={() => setPicking(null)}>
                                {t('web.cancel')}
                            </button>
                        </div>
                    )}
                </Show>
                <Show when={props.seen}>
                    <span class="msg-seen" data-ui="message-seen">
                        {t('web.messages.seen')}
                    </span>
                </Show>
            </div>
            <Show when={!m().deleted}>
                <div class="msg-tools" role="toolbar" aria-label={t('web.messages.actions')} data-ui="message-tools">
                    <For each={can('messages.react') ? props.quick.slice(0, 3) : []}>
                        {(emoji) => {
                            const mineNow = () => !!m().reactions.find((r) => r.emoji === emoji)?.mine;
                            return (
                                <button type="button" class="button ghost icon small" data-ui="message-quick" data-emoji={emoji} aria-pressed={mineNow() ? 'true' : 'false'} aria-label={t('web.messages.react_with', { emoji })} onClick={() => props.actions.react(m(), emoji, mineNow())}>
                                    <span aria-hidden="true">{emoji}</span>
                                </button>
                            );
                        }}
                    </For>
                    <button type="button" class="button ghost icon small" data-ui="message-reply-button" aria-label={t('web.messages.reply')} title={t('web.messages.reply')} onClick={() => props.actions.reply(m())}>
                        <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
                            <path d="M9 17 4 12l5-5M4 12h11a5 5 0 0 1 5 5v2" />
                        </svg>
                    </button>
                    <Menu
                        trigger={
                            <svg viewBox="0 0 24 24" width="16" height="16" fill="currentColor" aria-hidden="true">
                                <circle cx="5" cy="12" r="2" />
                                <circle cx="12" cy="12" r="2" />
                                <circle cx="19" cy="12" r="2" />
                            </svg>
                        }
                        label={t('web.messages.more_actions')}
                        entries={entries()}
                        onAction={act}
                        pendingLabel={t('web.pending')}
                        triggerClass="button ghost icon small"
                    />
                </div>
            </Show>
        </article>
    );
}
