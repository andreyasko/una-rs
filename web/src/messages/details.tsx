/**
 * A conversation's details, `/messages/{id}/details`
 * (docs/web-member-messenger.md, "Details"): its members a page at a time
 * (`listConversationMembers`) with each one's role, and the viewer's own
 * switches, Mute and Star. A pane beside the conversation on wide screens,
 * over it on narrow ones; Back closes it. Renaming, adding and removing
 * people, clearing, leaving and the conversation's search and saves are
 * stage 4i's.
 */
import { createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Me, Schemas } from '../app/api';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import * as api from './api';
import type { Conversation } from './model';
import { Face, profilePath } from './parts';
import { conversationPath } from './routes';

export function Details(props: { c: Conversation; me: Me; onChanged: (c: Conversation) => void }): JSX.Element {
    const [members, setMembers] = createSignal<Schemas['ConversationMember'][]>([]);
    const [cursor, setCursor] = createSignal<string | null>(null);
    const [failed, setFailed] = createSignal<unknown>(null);
    const [c, setC] = createSignal(props.c);
    const load = (from: string | null) =>
        api.members(props.c.id, from).then(
            (page) => {
                setMembers([...(from ? members() : []), ...page.items]);
                setCursor(page.next_cursor ?? null);
            },
            (e: unknown) => setFailed(e),
        );
    void load(null);
    const toggle = async (what: 'muted' | 'starred') => {
        const before = c();
        const next = { ...before, viewer: { ...before.viewer, [what]: !before.viewer[what] } };
        setC(next);
        try {
            const saved = await api.update(before.id, { [what]: next.viewer[what] });
            setC(saved);
            props.onChanged(saved);
        } catch (e) {
            setC(before);
            notify({ title: problemText(e), kind: 'error' });
        }
    };
    return (
        <aside class="thread-details" data-ui="thread-details-pane" aria-labelledby="details-heading">
            <div class="details-head">
                <h2 id="details-heading">{t('web.messages.details')}</h2>
                <a class="msg-tool" href={conversationPath(props.c.id)} aria-label={t('web.close')} data-ui="details-close">
                    ×
                </a>
            </div>
            <div class="details-switches">
                <label class="choice">
                    <input type="checkbox" role="switch" data-ui="details-mute" checked={c().viewer.muted} onChange={() => void toggle('muted')} />
                    {t('web.messages.mute')}
                </label>
                <label class="choice">
                    <input type="checkbox" role="switch" data-ui="details-star" checked={c().viewer.starred} onChange={() => void toggle('starred')} />
                    {t('web.messages.star')}
                </label>
            </div>
            <h3>{t('web.messages.members', { count: props.c.member_count })}</h3>
            <Show when={props.c.context}>
                {(x) => (
                    <p class="muted">
                        <a href={x().kind === 'group' ? `/groups/${x().id}` : `/events/${x().id}`}>{t(x().kind === 'group' ? 'web.messages.members_of_group' : 'web.messages.members_of_event')}</a>
                    </p>
                )}
            </Show>
            <Show when={failed()}>
                <p class="form-error" role="alert">
                    {problemText(failed())}
                </p>
            </Show>
            <ul class="details-members" data-ui="details-members">
                <For each={members()}>
                    {(m) => (
                        <li data-ui="details-member" data-id={m.profile.id}>
                            <a href={profilePath(m.profile)}>
                                <Face p={m.profile} size="small" />
                                <span>{m.profile.id === props.me.active_profile_id ? t('web.messages.you') : m.profile.display_name}</span>
                            </a>
                            <Show when={m.role === 'owner' || m.moderator}>
                                <span class="chip">{t(m.role === 'owner' ? 'web.messages.role.owner' : 'web.messages.role.moderator')}</span>
                            </Show>
                        </li>
                    )}
                </For>
            </ul>
            <Show when={cursor()}>
                {(from) => (
                    <button type="button" class="button small" onClick={() => void load(from())}>
                        {t('web.messages.more')}
                    </button>
                )}
            </Show>
        </aside>
    );
}
