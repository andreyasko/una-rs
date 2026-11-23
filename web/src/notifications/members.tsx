/**
 * A page for members: a guest is asked to sign in and brought back, and
 * while who is signed in isn't known (`GET /me` failed) it says so.
 */
import { Match, Switch } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { useLocation } from '../app/router';
import { me } from '../app/session';
import { NotFound, Unknown } from '../pages/not-found';

export function Members(props: { children: JSX.Element }): JSX.Element {
    const location = useLocation();
    return (
        <Switch>
            <Match when={me() === undefined}>
                <Unknown />
            </Match>
            <Match when={me() === null}>
                <NotFound mark="·" ui="members-only" title={t('web.members.sign_in.title')} text={t('web.members.sign_in.text')}>
                    <a class="button primary" href={`/sign-in?next=${encodeURIComponent(location.pathname)}`} data-ui="members-sign-in">
                        {t('menu.sign_in')}
                    </a>
                </NotFound>
            </Match>
            <Match when={true}>{props.children}</Match>
        </Switch>
    );
}
