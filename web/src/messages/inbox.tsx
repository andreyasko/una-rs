/**
 * The inbox (docs/web-member-messenger.md, "The inbox"): the viewer's
 * conversations, the newest message first, a page at a time, live by the
 * stream (store.ts). Filters are chips (All, Unread, Starred, Mentions),
 * addresses of their own; saved messages are a page of their own, linked
 * beside New. The search field finds conversations by name
 * (`/messages/search?q=`), asked once typing pauses. Each row is a link to
 * its conversation, the open one `aria-current`.
 */
import { createEffect, createSignal, For, Match, onCleanup, Show, Switch } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Me } from '../app/api';
import { t } from '../app/i18n';
import { problemText } from '../app/problems';
import { navigate } from '../app/router';
import { Icon } from '../frame/icon';
import { lastBy, type Conversation } from './model';
import { ContextChip, ConversationFace, nameOf, shortTime } from './parts';
import { conversationPath, FILTERS, inboxPath, type Filter, type Screen } from './routes';
import { failure, inbox, moreInbox, older, openInbox, phase } from './store';
import { Wait } from '../ui/wait';

export function InboxView(props: { screen: Screen; me: Me; open: string | null }): JSX.Element {
    const filter = (): Filter => (props.screen.kind === 'inbox' ? props.screen.filter : 'all');
    const q = () => (props.screen.kind === 'inbox' ? props.screen.q : '');
    createEffect(
        () => [filter(), q(), props.me.active_profile_id] as const,
        ([f, query]) => openInbox(f, query),
    );
    const [typed, setTyped] = createSignal(q());
    let timer: ReturnType<typeof setTimeout> | undefined;
    onCleanup(() => clearTimeout(timer));
    const search = (value: string) => {
        setTyped(value);
        clearTimeout(timer);
        timer = setTimeout(() => navigate(inboxPath('all', value.trim()), { replace: true, scroll: false }), 300);
    };
    let list: HTMLUListElement | undefined;
    const more = async () => {
        const first = await moreInbox();
        if (first) list?.querySelector<HTMLElement>(`[data-id="${first}"] a`)?.focus();
    };
    const me = () => props.me.active_profile_id;
    return (
        <div class="inbox" data-ui="inbox" data-filter={filter()}>
            {/* The sections' header (member/page-header.tsx) at the column's width: icon and title, then the actions. */}
            <div class="inbox-head page-head-row">
                <div class="page-head-lead">
                    <span class="page-head-icon" aria-hidden="true">
                        <Icon name="message-circle" />
                    </span>
                    {/* The page's heading while the inbox is the page; beside a conversation, that one's name is. */}
                    <Show when={props.screen.kind === 'inbox'} fallback={<h2 id="messages-heading" class="page-head-title">{t('web.messages.title')}</h2>}>
                        <h1 id="messages-heading" class="page-head-title">{t('web.messages.title')}</h1>
                    </Show>
                </div>
                <span class="inbox-actions page-head-actions">
                    <a class="button ghost icon small" href="/messages/saved" data-ui="messages-saved" aria-label={t('web.messages.saved_title')} title={t('web.messages.saved_title')} aria-current={props.screen.kind === 'saved' ? 'page' : undefined}>
                        <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
                            <path d="m19 21-7-4-7 4V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z" />
                        </svg>
                    </a>
                    {/* Compose as an icon, as messengers draw it: the column leaves the title no room beside the words. */}
                    <a class="button primary small icon" href="/messages/new" data-ui="messages-new" aria-label={t('web.messages.new')} title={t('web.messages.new')}>
                        <Icon name="square-pen" />
                    </a>
                </span>
            </div>
            <div class="inbox-search">
                <label class="visually-hidden" for="messages-search">
                    {t('web.messages.search')}
                </label>
                <input id="messages-search" class="ui-input" type="search" data-ui="messages-search" placeholder={t('web.messages.search')} value={typed()} onInput={(e) => search(e.currentTarget.value)} maxlength="100" />
            </div>
            <Show when={!q()}>
                <nav class="u-tabs inbox-filters" data-variant="capsule" data-size="sm" aria-label={t('web.messages.filters')} data-ui="inbox-filters">
                    <For each={FILTERS}>
                        {(f) => (
                            <a class="u-tab inbox-filter" href={inboxPath(f)} data-filter={f} aria-current={filter() === f ? 'page' : undefined}>
                                {t(`web.messages.filter.${f}`)}
                            </a>
                        )}
                    </For>
                </nav>
            </Show>
            <Switch>
                <Match when={phase() === 'failed'}>
                    <div class="inbox-failed" data-ui="inbox-failed">
                        <p class="form-error" role="alert">
                            {problemText(failure())}
                        </p>
                        <button type="button" class="button" onClick={() => openInbox(filter(), q())}>
                            {t('web.retry')}
                        </button>
                    </div>
                </Match>
                <Match when={phase() === 'ready' && inbox().items.length === 0}>
                    <p class="inbox-empty muted" data-ui="inbox-empty">
                        {q() ? t('web.messages.found_none') : t(`web.messages.empty.${filter()}`)}
                    </p>
                </Match>
                <Match when={phase() === 'ready'}>
                    <ul class="inbox-list" data-ui="inbox-list" ref={(el: HTMLUListElement) => (list = el)}>
                        <For each={inbox().items}>{(c) => <Row c={c} me={me()} open={props.open === c.id} />}</For>
                    </ul>
                    <Show when={inbox().more}>
                        <button type="button" class="button wide" data-ui="inbox-more" aria-busy={older() === 'loading' ? 'true' : undefined} onClick={() => void more()}>
                            {t('web.messages.more')}
                        </button>
                    </Show>
                </Match>
                <Match when={true}>
                    <Wait class="inbox-wait" />
                </Match>
            </Switch>
        </div>
    );
}

function Row(props: { c: Conversation; me: string | null; open: boolean }): JSX.Element {
    const name = () => nameOf(props.c, props.me);
    const excerpt = () => {
        const m = props.c.last_message;
        if (!m) return '';
        const text = m.deleted ? t('web.messages.deleted') : m.text || t('web.messages.attachment');
        const by = lastBy(props.c, props.me);
        return by ? t(by.kind === 'me' ? 'web.messages.excerpt.you' : 'web.messages.excerpt.member', { name: by.kind === 'member' ? by.name : '', text }) : text;
    };
    const unread = () => props.c.unread;
    return (
        <li class="inbox-row" data-ui="conversation-row" data-id={props.c.id} data-unread={unread() > 0 ? '' : undefined} data-muted={props.c.viewer.muted ? '' : undefined}>
            <a href={conversationPath(props.c.id)} aria-current={props.open ? 'page' : undefined}>
                <ConversationFace c={props.c} me={props.me} />
                <span class="inbox-words">
                    <span class="inbox-top">
                        <span class="inbox-name" data-ui="conversation-name">
                            {name()}
                        </span>
                        <ContextChip c={props.c} />
                        <Show when={props.c.viewer.starred}>
                            <span class="inbox-star" title={t('web.messages.starred')} aria-label={t('web.messages.starred')}>
                                <svg viewBox="0 0 24 24" width="16" height="16" fill="currentColor" aria-hidden="true">
                                    <path d="M12 2.5 14.9 8.4l6.5.9-4.7 4.6 1.1 6.5L12 17.3l-5.8 3.1 1.1-6.5L2.6 9.3l6.5-.9z" />
                                </svg>
                            </span>
                        </Show>
                        <Show when={props.c.viewer.muted}>
                            <span class="inbox-muted" title={t('web.messages.muted')} aria-label={t('web.messages.muted')}>
                                <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
                                    <path d="M8.7 3A6 6 0 0 1 18 8a21.3 21.3 0 0 0 .6 5M17 17H3s3-2 3-9a4.67 4.67 0 0 1 .3-1.7M10.3 21a1.94 1.94 0 0 0 3.4 0M2 2l20 20" />
                                </svg>
                            </span>
                        </Show>
                        <time class="inbox-time" datetime={props.c.last_message?.created_at ?? props.c.created_at}>
                            {shortTime(props.c.last_message?.created_at ?? props.c.created_at)}
                        </time>
                    </span>
                    <span class="inbox-bottom">
                        <span class="inbox-excerpt" data-ui="conversation-excerpt">
                            {excerpt()}
                        </span>
                        <Show when={props.c.mentions > 0}>
                            <span class="badge inbox-mention" aria-hidden="true">
                                @
                            </span>
                        </Show>
                        <Show when={unread() > 0}>
                            <span class="badge inbox-unread" data-ui="conversation-unread" aria-hidden="true">
                                {unread() > 99 ? '99+' : unread()}
                            </span>
                            <span class="visually-hidden">{t('web.messages.unread', { count: unread() })}</span>
                        </Show>
                    </span>
                </span>
            </a>
        </li>
    );
}
