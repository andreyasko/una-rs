/**
 * The head of the first column of threads, the channels of a group or every group's threads: the sections' header
 * (member/page-header.tsx) at the column's width, its actions as icons alone. `heading` is whether the column is the
 * page, whose heading it has then; beside a thread, the thread's is.
 */
import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { Icon } from '../frame/icon';

export function ColumnHead(props: { heading: boolean; children?: JSX.Element }): JSX.Element {
    return (
        <div class="threads-head page-head-row">
            <div class="page-head-lead">
                <span class="page-head-icon" aria-hidden="true">
                    <Icon name="message-circle" />
                </span>
                <Show when={props.heading} fallback={<h2 id="threads-heading" class="page-head-title">{t('web.threads.title')}</h2>}>
                    <h1 id="threads-heading" class="page-head-title">{t('web.threads.title')}</h1>
                </Show>
            </div>
            <div class="page-head-actions">{props.children}</div>
        </div>
    );
}
