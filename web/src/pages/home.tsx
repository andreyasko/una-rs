/**
 * `/`: the site and a way in for a guest, as the layout's home page when
 * una-rs rendered it (its splash and blocks) and the app's own otherwise;
 * for a member, the layout's home with their feed, the member app's lazy
 * chunk (member/page.tsx), so a guest's first load doesn't carry it.
 */
import { lazy, Loading, Show } from 'solid-js';
import { patient } from '../app/chunks';
import type { JSX } from '@solidjs/web';
import { rendered } from '../app/embedded';
import { t } from '../app/i18n';
import { me } from '../app/session';
import { branding } from '../app/site';
import { useTitle } from '../frame/title';

const MemberPage = lazy(patient(() => import('../member/page').then((m) => ({ default: m.MemberPage }))));
// Only when GET /me failed at boot: lazy, as the not-found page is.
const Unknown = lazy(patient(() => import('./not-found').then((m) => ({ default: m.Unknown }))));
// The home page una-rs rendered for guests (its splash, its blocks): taken over as the layout says.
const Resolved = lazy(patient(() => import('./resolved').then((m) => ({ default: m.Resolved }))));

export function Home(): JSX.Element {
    return (
        <Show
            when={me()}
            fallback={
                me() === null ? (
                    rendered('/') ? (
                        <Loading>
                            <Resolved />
                        </Loading>
                    ) : (
                        <GuestHome />
                    )
                ) : (
                    <Loading>
                        <Unknown />
                    </Loading>
                )
            }
        >
            {(m) => (
                <Loading fallback={<div class="page narrow" aria-busy="true" />}>
                    <MemberPage me={m()} />
                </Loading>
            )}
        </Show>
    );
}

function GuestHome(): JSX.Element {
    useTitle(() => (branding() ? t('page.home.welcome', { site: branding()!.name }) : ''), true);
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
