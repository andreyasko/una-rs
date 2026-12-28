/**
 * The bell's quick view: the latest few notifications in a popover by the
 * bell, with a way to the full page. Loaded when the bell is pressed
 * (frame.tsx's `OnIntent`), with UI SDK's popover and the list's code.
 *
 * Looking isn't reading here: opening it marks nothing, so the count
 * stays until a row is followed, "Mark all as read" is pressed or the
 * page is opened. What arrived since the list was read is shown as it
 * opens; what arrives while it is open waits behind "Show N new", as on
 * the page.
 */
import { Match, Show, Switch } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { badges } from '../app/live';
import { problemText } from '../app/problems';
import { Popover } from '../ui/popover';
import { Rows } from './list';
import { failure, held, load, open, phase, readAll, showWaiting } from './store';

/** Rows the quick view shows. */
const LATEST = 6;

/** `rail`: its button is a row of the sidebar, which it opens beside; the top bar's opens it below. */
export function Quick(props: { trigger: JSX.Element; label: string; rail: boolean }): JSX.Element {
    let close = () => {};
    const show = () => {
        open();
        showWaiting();
    };
    show();
    const waiting = () => held().waiting.length;
    const unread = () => badges().notifications ?? 0;
    return (
        <Popover
            ui="bell"
            wide
            trigger={props.trigger}
            label={props.label}
            title={t('page.notifications')}
            triggerClass={props.rail ? 'u-tab nav-item' : 'button ghost icon bell-button'}
            side={props.rail ? 'end' : 'bottom'}
            align={props.rail ? 'start' : 'end'}
            openOnMount
            onOpenChange={(opened) => opened && show()}
            api={(api) => (close = api.close)}
        >
            <p class="visually-hidden" role="status">
                {waiting() > 0 ? t('web.notifications.arrived', { count: waiting() }) : ''}
            </p>
            <Show when={waiting() > 0}>
                <button type="button" class="button primary small note-new" data-ui="bell-new" onClick={() => void showWaiting()}>
                    {t('web.notifications.show_new', { count: waiting() })}
                </button>
            </Show>
            <Switch>
                <Match when={phase() === 'failed'}>
                    <p class="form-error" role="alert">
                        {problemText(failure())}
                    </p>
                    <button type="button" class="button small" onClick={() => void load()}>
                        {t('web.retry')}
                    </button>
                </Match>
                <Match when={phase() !== 'ready'}>
                    <p class="muted" aria-busy="true">
                        {t('web.pending')}
                    </p>
                </Match>
                <Match when={held().shown.length === 0}>
                    <p class="muted" data-ui="bell-empty">
                        {t('web.notifications.empty')}
                    </p>
                </Match>
                <Match when={true}>
                    <Rows items={held().shown.slice(0, LATEST)} label={t('page.notifications')} onFollow={() => close()} />
                </Match>
            </Switch>
            <div class="actions note-foot">
                <a class="button small primary" href="/notifications" data-ui="bell-all" onClick={() => close()}>
                    {t('web.notifications.all')}
                </a>
                <button type="button" class="button small" data-ui="bell-read-all" aria-disabled={unread() > 0 ? undefined : 'true'} onClick={() => unread() > 0 && readAll()}>
                    {t('web.notifications.read_all')}
                </button>
            </div>
        </Popover>
    );
}
