/**
 * A member's home: who you are, the session's live state, and the account's
 * profiles when there is more than one, with a switch between them. The
 * feed comes with stage 4. A lazy chunk, which guests never load.
 */
import { createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Me } from '../app/api';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { badges, status } from '../app/live';
import { activeProfile, switchProfile } from '../app/session';
import { canOpenStudio } from '../app/studio-access';
import { Avatar } from '../frame/frame';

export function MemberHome(props: { me: Me }): JSX.Element {
    const profile = () => activeProfile(props.me);
    const [switching, setSwitching] = createSignal<string | null>(null);
    const act = async (id: string) => {
        setSwitching(id);
        try {
            await switchProfile(id);
            notify({ title: t('web.account.switched'), kind: 'success' });
        } catch (e) {
            notify({ title: problemText(e), kind: 'error' });
        } finally {
            setSwitching(null);
        }
    };
    return (
        <div class="page narrow" data-ui="member-home">
            <section class="card who">
                <Avatar name={profile()?.display_name ?? props.me.account.email} src={profile()?.avatar} large />
                <div class="who-text">
                    <p class="eyebrow">{t('web.home.signed_in_as')}</p>
                    <h1 data-ui="who">{profile()?.display_name ?? props.me.account.email}</h1>
                    <p class="muted">
                        <Show when={profile()?.handle}>{(h) => <span>@{h()} · </span>}</Show>
                        {props.me.account.email}
                    </p>
                </div>
            </section>
            <dl class="facts card">
                <dt>{t('web.home.roles')}</dt>
                <dd>
                    <For each={props.me.roles}>{(r) => <span class="chip">{r}</span>}</For>
                </dd>
                <dt>{t('web.home.live')}</dt>
                <dd data-ui="live">{t(`web.live.${status()}`)}</dd>
                <dt>{t('web.home.notifications')}</dt>
                <dd>{t('web.home.unread', { count: badges().notifications ?? 0 })}</dd>
                <Show when={canOpenStudio(props.me)}>
                    <dt>{t('menu.studio')}</dt>
                    <dd>
                        <a href="/studio">{t('web.home.open_studio')}</a>
                    </dd>
                </Show>
            </dl>
            <Show when={props.me.profiles.length > 1}>
                <section class="card">
                    <h2>{t('web.home.profiles', { count: props.me.profiles.length })}</h2>
                    <ul class="rows" data-ui="profiles">
                        <For each={props.me.profiles}>
                            {(p) => (
                                <li class="row">
                                    <Avatar name={p.display_name} src={p.avatar} />
                                    <span class="grow">
                                        {p.display_name}
                                        <Show when={p.handle}>{(h) => <small class="muted"> @{h()}</small>}</Show>
                                    </span>
                                    <Show
                                        when={p.id !== props.me.active_profile_id}
                                        fallback={<span class="chip accent">{t('web.home.acting')}</span>}
                                    >
                                        <button type="button" class="button small" disabled={switching() !== null} onClick={() => void act(p.id)}>
                                            {t('web.home.act_as')}
                                        </button>
                                    </Show>
                                </li>
                            )}
                        </For>
                    </ul>
                </section>
            </Show>
        </div>
    );
}
