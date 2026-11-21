/**
 * `/`: the site and a way in for a guest; for a member, their home, a lazy
 * chunk (member-home.tsx) so a guest's first load doesn't carry it.
 */
import { lazy, Loading, Show } from 'solid-js';
import { patient } from '../app/chunks';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { me } from '../app/session';
import { branding } from '../app/site';
import { useTitle } from '../frame/title';

const MemberHome = lazy(patient(() => import('./member-home').then((m) => ({ default: m.MemberHome }))));
// Only when GET /me failed at boot: lazy, as the not-found page is.
const Unknown = lazy(patient(() => import('./not-found').then((m) => ({ default: m.Unknown }))));

export function Home(): JSX.Element {
    return (
        <Show
            when={me()}
            fallback={
                me() === null ? (
                    <GuestHome />
                ) : (
                    <Loading>
                        <Unknown />
                    </Loading>
                )
            }
        >
            {(m) => (
                <Loading fallback={<div class="page narrow" aria-busy="true" />}>
                    <MemberHome me={m()} />
                </Loading>
            )}
        </Show>
    );
}

function GuestHome(): JSX.Element {
    useTitle(() => branding()?.name ?? '');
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
