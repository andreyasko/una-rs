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
import { useTitle, welcome } from '../frame/title';
import { Wait } from '../ui/wait';

// The member app (docs/web-member.md), which main.tsx's other paths draw too: one lazy component, so the chunk asked
// for once (at boot, or for a page drawn from the store, app/offline.tsx) draws it at once on any of them.
export const MemberPage = lazy(patient(() => import('../member/page').then((m) => ({ default: m.MemberPage }))));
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
                <Loading fallback={<Wait class="page narrow" />}>
                    <MemberPage me={m()} />
                </Loading>
            )}
        </Show>
    );
}

function GuestHome(): JSX.Element {
    useTitle(welcome);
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
