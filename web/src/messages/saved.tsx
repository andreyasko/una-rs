/**
 * Saved messages, `/messages/saved` (docs/web-member-messenger.md, variant
 * 6): the viewer's saved messages from every conversation, the latest saved
 * first, a page at a time, each with its conversation's name, opening that
 * conversation at it, and Unsave. The names come from the conversations
 * holding saves (`listConversations?filter=saved`), asked once. It follows
 * the viewer's other devices (`messages.saved`, found.tsx).
 */
import { createSignal } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Me } from '../app/api';
import { t } from '../app/i18n';
import { useTitle } from '../frame/title';
import * as api from './api';
import { FoundList, FoundRow, savedList, Unsave } from './found';
import { nameOf } from './parts';
import { conversationPath, inboxPath } from './routes';

export function Saved(props: { me: Me }): JSX.Element {
    useTitle(() => t('web.messages.saved_title'));
    const found = savedList();
    const [names, setNames] = createSignal<Map<string, string>>(new Map());
    void api.savedIn().then(
        (page) => setNames(new Map(page.items.map((c) => [c.id, nameOf(c, props.me.active_profile_id)]))),
        () => {},
    );
    return (
        <div class="msg-thread saved" data-ui="saved">
            <header class="thread-head">
                <a class="button ghost icon thread-back" href={inboxPath()} aria-label={t('web.messages.back')}>
                    <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
                        <path d="m15 18-6-6 6-6" />
                    </svg>
                </a>
                <h1>{t('web.messages.saved_title')}</h1>
            </header>
            <div class="thread-scroll">
                <FoundList
                    found={found}
                    empty={t('web.messages.saved_none')}
                    label={t('web.messages.saved_title')}
                    row={(m) => (
                        <FoundRow m={m} me={props.me.active_profile_id} href={conversationPath(m.conversation_id, m.id)} where={names().get(m.conversation_id) ?? null}>
                            <Unsave m={m} onDone={() => found.drop(m.id)} />
                        </FoundRow>
                    )}
                />
            </div>
        </div>
    );
}
