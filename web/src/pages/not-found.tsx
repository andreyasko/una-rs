/** A page that isn't there, or isn't this viewer's to see. */
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';

export function NotFound(props: { mark?: string; title?: string; text?: string; children?: JSX.Element }): JSX.Element {
    return (
        <div class="page narrow empty-state" data-ui="not-found">
            <p class="big-code" aria-hidden="true">
                {props.mark ?? '404'}
            </p>
            <h1>{props.title ?? t('web.not_found.title')}</h1>
            <p class="muted">{props.text ?? t('web.not_found.text')}</p>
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
