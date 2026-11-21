/**
 * `/`: the site and a way in for a guest; for a member, their home, a lazy
 * chunk (member-home.tsx) so a guest's first load doesn't carry it.
 */
import { lazy, Loading, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { me } from '../app/session';
import { branding } from '../app/site';

const MemberHome = lazy(() => import('./member-home').then((m) => ({ default: m.MemberHome })));

export function Home(): JSX.Element {
    return (
        <Show when={me()} fallback={<GuestHome />}>
            {(m) => (
                <Loading fallback={<div class="page narrow" aria-busy="true" />}>
                    <MemberHome me={m()} />
                </Loading>
            )}
        </Show>
    );
}

function GuestHome(): JSX.Element {
    return (
        <div class="page narrow hero" data-ui="guest-home">
            <h1>{branding()?.name ?? ''}</h1>
            <p class="lead">{t('web.home.guest.lead')}</p>
            <div class="actions start">
                <a class="button primary" href="/sign-in">
                    {t('menu.sign_in')}
                </a>
                <a class="button" href="/sign-up">
                    {t('menu.sign_up')}
                </a>
            </div>
        </div>
    );
}
