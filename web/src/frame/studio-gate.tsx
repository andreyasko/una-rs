/**
 * `/studio` and everything under it. Studio's code is a lazy chunk that this
 * gate loads only when `canOpenStudio(me)` holds: a guest is asked to sign
 * in, a member without access is told so, and neither downloads any of it.
 * While who is signed in isn't known (`GET /me` failed), it says so and
 * offers to ask again, rather than telling an admin they have no access.
 * Not a Studio module itself: it is the member entry's, and
 * scripts/check-build.mjs fails if a module under src/studio/ ever becomes a
 * static import of that entry.
 */
import { lazy, Loading, Match, Switch } from 'solid-js';
import { patient } from '../app/chunks';
import { useLocation } from '../app/router';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { me } from '../app/session';
import { canOpenStudio } from '../app/studio-access';
import { NotFound, Unknown } from '../pages/not-found';
import { Wait } from '../ui/wait';

const Studio = lazy(patient(() => import('../studio/studio').then((m) => ({ default: m.Studio }))));

export function StudioGate(): JSX.Element {
    const location = useLocation();
    return (
        <Switch>
            {/* Not known (GET /me failed at boot): neither a guest nor a member without access. */}
            <Match when={me() === undefined}>
                <Unknown />
            </Match>
            <Match when={me() === null}>
                <NotFound mark="·" title={t('web.studio.sign_in.title')} text={t('web.studio.sign_in.text')}>
                    <a class="button primary" href={`/sign-in?next=${encodeURIComponent(location.pathname)}`} data-ui="studio-sign-in">
                        {t('menu.sign_in')}
                    </a>
                </NotFound>
            </Match>
            <Match when={!canOpenStudio(me())}>
                <NotFound mark="403" title={t('web.studio.denied.title')} text={t('web.studio.denied.text')} />
            </Match>
            <Match when={true}>
                <Loading fallback={<Wait class="page" />}>
                    <Studio />
                </Loading>
            </Match>
        </Switch>
    );
}
