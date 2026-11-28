/**
 * Beside a member's home feed (member/page.tsx): the session's facts and
 * live state, and the account's profiles when there is more than one, with
 * a switch between them. The header's account button already says who is
 * signed in, so this names the page only for assistive tech. Part of the
 * member app's lazy chunk, which guests never load.
 */
import { createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Me } from '../app/api';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { badges, status } from '../app/live';
import { switchProfile } from '../app/auth';
import { canOpenStudio } from '../app/studio-access';
import { Avatar } from '../frame/frame';
import { useTitle } from '../frame/title';

export function MemberHome(props: { me: Me }): JSX.Element {
    const [switching, setSwitching] = createSignal<string | null>(null);
    useTitle(() => t('menu.home'));
    const act = async (id: string) => {
        if (switching() !== null) return;
        setSwitching(id);
        try {
            await switchProfile(id);
            // The pressed button is now the "Active" chip: focus goes to the list's heading, above the row that says so
            // (and if the page is drawn again for the new profile, member/page.tsx puts it there: data-switch-focus).
            queueMicrotask(() => document.querySelector<HTMLElement>('[data-ui="profiles-title"]')?.focus());
            notify({ title: t('web.account.switched'), kind: 'success' });
        } catch (e) {
            notify({ title: problemText(e), kind: 'error' });
        } finally {
            setSwitching(null);
        }
    };
    return (
        <div class="member-home" data-ui="member-home">
            <h1 class="visually-hidden">{t('menu.home')}</h1>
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
                    <h2 data-ui="profiles-title" data-switch-focus tabindex="-1">{t('web.home.profiles', { count: props.me.profiles.length })}</h2>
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
                                        {/* aria-disabled, not disabled, while switching: a disabled button drops focus. */}
                                        <button type="button" class="button small" aria-disabled={switching() !== null ? 'true' : undefined} onClick={() => void act(p.id)}>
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
