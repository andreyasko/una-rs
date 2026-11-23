/**
 * Saved messages, `/messages/saved` (docs/web-member-messenger.md, variant
 * 6): the viewer's saved messages from every conversation, the latest saved
 * first, a page at a time, each opening its conversation at it. Saving and
 * taking out are a message's own (message.tsx); this list is read when it
 * is opened.
 */
import { createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Me } from '../app/api';
import { t } from '../app/i18n';
import { problemText } from '../app/problems';
import { useTitle } from '../frame/title';
import * as api from './api';
import type { Message } from './model';
import { clock, Face, whole } from './parts';
import { conversationPath, inboxPath } from './routes';

export function Saved(props: { me: Me }): JSX.Element {
    useTitle(() => t('web.messages.saved_title'));
    const [items, setItems] = createSignal<Message[]>([]);
    const [cursor, setCursor] = createSignal<string | null>(null);
    const [phase, setPhase] = createSignal<'loading' | 'ready' | 'failed'>('loading');
    const [error, setError] = createSignal<unknown>(null);
    const load = async (from: string | null) => {
        setPhase('loading');
        try {
            const page = await api.saved(from);
            setItems([...(from ? items() : []), ...page.items]);
            setCursor(page.next_cursor ?? null);
            setPhase('ready');
        } catch (e) {
            setError(e);
            setPhase('failed');
        }
    };
    void load(null);
    return (
        <div class="thread saved" data-ui="saved">
            <header class="thread-head">
                <a class="msg-tool thread-back" href={inboxPath()} aria-label={t('web.messages.back')}>
                    <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
                        <path d="m15 18-6-6 6-6" />
                    </svg>
                </a>
                <h1>{t('web.messages.saved_title')}</h1>
            </header>
            <div class="thread-scroll">
                <Show when={phase() === 'failed'}>
                    <p class="form-error" role="alert">
                        {problemText(error())}
                    </p>
                </Show>
                <Show when={phase() === 'ready' && !items().length}>
                    <p class="muted inbox-empty">{t('web.messages.saved_none')}</p>
                </Show>
                <ul class="saved-list">
                    <For each={items()}>
                        {(m) => (
                            <li class="saved-row" data-ui="saved-row" data-id={m.id}>
                                <a href={conversationPath(m.conversation_id, m.id)}>
                                    <Face p={m.author} size="small" />
                                    <span class="inbox-words">
                                        <span class="inbox-top">
                                            <span class="inbox-name">{m.author?.id === props.me.active_profile_id ? t('web.messages.you') : (m.author?.display_name ?? t('web.messages.someone'))}</span>
                                            <time class="inbox-time" datetime={m.created_at} title={whole(m.created_at)}>
                                                {clock(m.created_at)}
                                            </time>
                                        </span>
                                        <span class="inbox-excerpt">{m.text || t('web.messages.attachment')}</span>
                                    </span>
                                </a>
                            </li>
                        )}
                    </For>
                </ul>
                <Show when={cursor()}>
                    {(c) => (
                        <button type="button" class="button wide" aria-busy={phase() === 'loading' ? 'true' : undefined} onClick={() => void load(c())}>
                            {t('web.messages.more')}
                        </button>
                    )}
                </Show>
            </div>
        </div>
    );
}
