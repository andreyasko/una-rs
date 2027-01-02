/**
 * In place of a page that failed: what went wrong, or, with no `error`, that
 * una-rs has no page there, or none this viewer may see. The app's
 * own screens for members are among them (the messenger, a group's threads,
 * settings, payments): una-rs sends a guest there to sign in first, but one
 * whose session has ended, or whose browser opens the app from its store,
 * comes here, and is asked to sign in rather than told there is no page.
 */
import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { useLocation } from '../app/router';
import { problemText } from '../app/problems';
import { me } from '../app/session';
import { Members } from '../notifications/members';
import { NotFound } from './not-found';

/** What una-rs asks a guest to sign in for (`a_members` in crates/una-web/src/settings.rs, and the messenger). */
const A_MEMBERS = /^\/(?:(?:messages|threads|settings|payments)(?:\/|$)|confirm\/?$|groups\/[^/]+\/threads(?:\/|$))/;

export function Missing(props: { error: unknown }): JSX.Element {
    return (
        <Show when={props.error} fallback={<NoPage />}>
            <div class="page narrow">
                <p class="form-error" role="alert">
                    {problemText(props.error)}
                </p>
            </div>
        </Show>
    );
}

function NoPage(): JSX.Element {
    const location = useLocation();
    return (
        <Show when={me() === null && A_MEMBERS.test(location.pathname)} fallback={<NotFound />}>
            <Members>
                <NotFound />
            </Members>
        </Show>
    );
}
