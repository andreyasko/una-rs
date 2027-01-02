/** A page that isn't there, or isn't this viewer's to see. */
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { loadMe } from '../app/session';
import { useTitle } from '../frame/title';

export function NotFound(props: { mark?: string; title?: string; text?: string; ui?: string; alert?: boolean; children?: JSX.Element }): JSX.Element {
    const title = () => props.title ?? t('web.not_found.title');
    useTitle(title);
    return (
        <div class="page narrow empty-state" data-ui={props.ui ?? 'not-found'}>
            <p class="big-code" aria-hidden="true">
                {props.mark ?? '404'}
            </p>
            <h1>{title()}</h1>
            <p class="muted" role={props.alert ? 'alert' : undefined}>
                {props.text ?? t('web.not_found.text')}
            </p>
            <div class="actions center">
                {props.children ?? (
                    <a class="button" href="/">
                        {t('web.not_found.home')}
                    </a>
                )}
            </div>
        </div>
    );
}

/** `GET /me` failed for another reason than a 401 (a restart, the network): who is signed in isn't known yet. */
export function Unknown(): JSX.Element {
    return (
        <NotFound mark="…" ui="me-unknown" title={t('web.session.unknown.title')} text={t('web.session.unknown.text')}>
            <button type="button" class="button primary" onClick={() => void loadMe().catch(() => {})}>
                {t('web.retry')}
            </button>
        </NotFound>
    );
}
