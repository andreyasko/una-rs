/** Why a member's page couldn't be asked for, with a way to ask again (member/page.tsx, member/elsewhere.tsx). */
import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Problem } from '../app/api';
import { t } from '../app/i18n';
import { offline } from '../app/kept';
import { problemText } from '../app/problems';
import { fromServer } from '../app/router';
import { NotFound } from '../pages/not-found';
import { Wait } from '../ui/wait';

/** A page asked for with no network that the store doesn't keep: it says it needs a connection. */
const UNSAVED = Symbol('unsaved');

/** What `Failure` is given for `error`: with no network, a page the store doesn't keep says plainly that it needs one. */
export const whyNot = (error: unknown): unknown => (offline() && (!(error instanceof Problem) || error.status === 0) ? UNSAVED : error);

export function Failure(props: { error: unknown; retry: () => void }): JSX.Element {
    if (props.error === UNSAVED)
        return (
            <NotFound mark="…" ui="page-unsaved" title={t('web.offline.unsaved.title')} text={t('web.offline.unsaved.text')}>
                <button type="button" class="button primary" onClick={props.retry}>
                    {t('web.retry')}
                </button>
            </NotFound>
        );
    const unknown = () => props.error instanceof Problem && (props.error.status === 404 || props.error.code === 'not_resolvable');
    // Reached in the page, it may be an address the server answers itself (a redirect, a file).
    if (unknown() && fromServer()) return <Wait class="page narrow" />;
    return (
        <Show when={!unknown()} fallback={<NotFound />}>
            <div class="page narrow" data-ui="member-failed">
                <p class="form-error" role="alert">
                    {problemText(props.error)}
                </p>
                <div class="actions start">
                    <button type="button" class="button primary" onClick={props.retry}>
                        {t('web.retry')}
                    </button>
                </div>
            </div>
        </Show>
    );
}
