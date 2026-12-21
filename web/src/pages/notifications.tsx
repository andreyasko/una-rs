/**
 * `/notifications`: the acting profile's notifications, newest first
 * (docs/web-member-notifications.md). A lazy route.
 *
 * - Showing a row marks it read (the page asks once for each page of rows
 *   it shows, never per row), and so does following one; "Mark all as
 *   read" marks the ones not loaded too. Rows this visit marked keep their
 *   dot until the page is left, so what was new can still be told.
 * - Older pages come as the end of the list scrolls into view, and from
 *   the "Show older" button, which moves focus to the first row it added.
 * - New ones wait behind "Show N new", said once in a polite live region:
 *   nothing being read moves. Pressing it puts them on top and moves focus
 *   to the first.
 */
import { createEffect, Match, onCleanup, onSettled, Show, Switch } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { badges } from '../app/live';
import { problemText } from '../app/problems';
import { me } from '../app/session';
import { Icon } from '../frame/icon';
import { useTitle } from '../frame/title';
import { focusRow, Rows } from '../notifications/list';
import { unreadIds } from '../notifications/logic';
import { Members } from '../notifications/members';
import { failure, held, load, loadOlder, older, open, phase, read, readAll, settle, showWaiting } from '../notifications/store';
import { Wait, Busy } from '../ui/wait';

export function Notifications(): JSX.Element {
    return (
        <Members>
            <Page />
        </Members>
    );
}

function Page(): JSX.Element {
    useTitle(() => t('page.notifications'));
    let root: HTMLDivElement | undefined;
    let sentinel: HTMLDivElement | undefined;
    const asked = new Set<string>();

    // The list is the acting profile's: read as the page shows, and again for another profile.
    createEffect(
        () => me()?.active_profile_id ?? null,
        (profile) => {
            if (profile) open();
        },
    );
    // What the page shows is seen: one ask for the unread rows of each page it shows.
    createEffect(
        () => (phase() === 'ready' ? unreadIds(held().shown).join(',') : ''),
        (ids) => {
            // Each row once a visit: a refused read puts its rows back unread, and isn't asked again by itself.
            const mine = ids ? ids.split(',').filter((id) => !asked.has(id)) : [];
            for (const id of mine) asked.add(id);
            if (mine.length > 0) read(mine, true);
        },
    );
    onSettled(() => {
        if (!sentinel || typeof IntersectionObserver === 'undefined') return;
        const watcher = new IntersectionObserver((entries) => entries.some((e) => e.isIntersecting) && void loadOlder(), { rootMargin: '200px' });
        watcher.observe(sentinel);
        return () => watcher.disconnect();
    });
    onCleanup(settle);

    const waiting = () => held().waiting.length;
    const unread = () => badges().notifications ?? 0;
    return (
        <div class="page narrow" data-ui="notifications" ref={root}>
            {/* The sections' header (member/page-header.tsx): icon and title, then the actions. */}
            <header class="page-head">
                <div class="page-head-row">
                    <div class="page-head-lead">
                        <span class="page-head-icon" aria-hidden="true">
                            <Icon name="bell" />
                        </span>
                        <h1 class="page-head-title">{t('page.notifications')}</h1>
                    </div>
                    <div class="page-head-actions">
                        {/* aria-disabled, not disabled: a disabled button drops focus as the last one is read. */}
                        <button type="button" class="button small" data-ui="notifications-read-all" aria-disabled={unread() > 0 ? undefined : 'true'} onClick={() => unread() > 0 && readAll()}>
                            <Icon name="circle-check" />
                            <span class="page-head-label">{t('web.notifications.read_all')}</span>
                        </button>
                        <a class="button small icon" href="/settings/notifications" data-ui="notifications-settings-link" aria-label={t('web.notifications.settings')} title={t('web.notifications.settings')}>
                            <Icon name="settings" />
                        </a>
                    </div>
                </div>
            </header>
            <p class="visually-hidden" role="status" data-ui="notifications-status">
                {waiting() > 0 ? t('web.notifications.arrived', { count: waiting() }) : ''}
            </p>
            <Show when={waiting() > 0}>
                <button type="button" class="button primary small note-new" data-ui="notifications-new" onClick={() => focusRow(root, showWaiting())}>
                    {t('web.notifications.show_new', { count: waiting() })}
                </button>
            </Show>
            <Switch>
                <Match when={phase() === 'failed'}>
                    <div class="card">
                        <p class="form-error" role="alert">
                            {problemText(failure())}
                        </p>
                        <button type="button" class="button" data-ui="notifications-retry" onClick={() => void load()}>
                            {t('web.retry')}
                        </button>
                    </div>
                </Match>
                <Match when={phase() !== 'ready'}>
                    <Wait class="card" />
                </Match>
                <Match when={held().shown.length === 0}>
                    <p class="card muted" data-ui="notifications-empty">
                        {t('web.notifications.empty')}
                    </p>
                </Match>
                <Match when={true}>
                    <section class="card note-card">
                        <Rows items={held().shown} label={t('page.notifications')} />
                    </section>
                </Match>
            </Switch>
            {/* Older rows load as this comes near; the site's footer steps aside until there are none (frame/footer.tsx). */}
            <div ref={sentinel} aria-hidden="true" data-endless={phase() === 'ready' && held().more ? '' : undefined} />
            <Show when={phase() === 'ready' && held().more}>
                <Show when={older() === 'failed'}>
                    <p class="form-error" role="alert">
                        {problemText(failure())}
                    </p>
                </Show>
                <div class="actions center">
                    <button
                        type="button"
                        class="button"
                        data-ui="notifications-older"
                        aria-disabled={older() === 'loading' ? 'true' : undefined}
                        onClick={() => void loadOlder().then((id) => focusRow(root, id))}
                    >
                        {older() === 'loading' ? <Busy>{t('web.pending')}</Busy> : t('web.notifications.older')}
                    </button>
                </div>
            </Show>
        </div>
    );
}
