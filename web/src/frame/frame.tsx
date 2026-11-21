/**
 * The frame every page sits in: a skip link, the top bar (the site, the
 * sections, display settings, the account), the page, and the hosts the app
 * shows things in from anywhere: the confirm dialog and toasts.
 *
 * Everything that comes from UI SDK here loads on intent or when first
 * needed, never with the first load: the account menu and the display
 * popover when pressed (`OnIntent`), the confirm dialog when a write asks
 * for it, the toast region with the first toast.
 */
import { createEffect, createSignal, lazy, Loading, Show } from 'solid-js';
import { useLocation } from '@solidjs/router';
import type { JSX } from '@solidjs/web';
import { onConfirmationRequired } from '../app/api';
import { t } from '../app/i18n';
import { listen, wanted } from '../app/notify';
import { badges, status } from '../app/live';
import { activeProfile, loadMe, me } from '../app/session';
import { branding } from '../app/site';
import { canOpenStudio } from '../app/studio-access';
import { OnIntent } from './intent';

const ConfirmDialog = lazy(() => import('./confirm').then((m) => ({ default: m.ConfirmDialog })));
const Toasts = lazy(() => import('../ui/toast').then((m) => ({ default: m.Toasts })));

/** A picture or the first letter, for a profile. Sized by class: una-rs's CSP allows no inline styles. */
export function Avatar(props: { name: string; src?: string | null; large?: boolean }): JSX.Element {
    return (
        <span class={props.large ? 'avatar large' : 'avatar'} aria-hidden="true">
            {props.src ? <img src={`${props.src}?size=thumb`} alt="" /> : (props.name.trim()[0] ?? '?').toUpperCase()}
        </span>
    );
}

/** Display settings: sliders. */
const Gear = () => (
    <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true">
        <path d="M4 7h9M17 7h3M4 17h3M11 17h9" />
        <circle cx="15" cy="7" r="2" />
        <circle cx="9" cy="17" r="2" />
    </svg>
);

function Bar(): JSX.Element {
    const location = useLocation();
    const here = (path: string) => (path === '/' ? location.pathname === '/' : location.pathname === path || location.pathname.startsWith(path + '/'));
    const profile = () => activeProfile();
    const unread = () => badges().notifications ?? 0;
    return (
        <header class="bar">
            <a class="brand" href="/">
                <span class="brand-mark" aria-hidden="true" />
                <span class="brand-name">{branding()?.name ?? ''}</span>
            </a>
            <nav class="sections" aria-label={t('web.nav.sections')}>
                <a href="/" aria-current={here('/') ? 'page' : undefined}>
                    {t('menu.home')}
                </a>
                <Show when={canOpenStudio(me())}>
                    <a href="/studio" aria-current={here('/studio') ? 'page' : undefined} data-ui="nav-studio">
                        {t('menu.studio')}
                    </a>
                </Show>
            </nav>
            <span class="grow" />
            <OnIntent
                load={() => import('./display')}
                button={(on) => (
                    <button type="button" class="bar-button icon-only" aria-label={t('web.display.title')} aria-haspopup="dialog" data-ui="popover-trigger" {...on}>
                        <Gear />
                    </button>
                )}
            >
                {(m) => <m.Display trigger={<Gear />} opened />}
            </OnIntent>
            <Show
                when={me()}
                fallback={
                    // Undefined: /me failed (a restart, the network), so who is signed in isn't known; not a guest.
                    me() === null ? (
                        <a class="button primary small" href="/sign-in" data-ui="sign-in-link">
                            {t('menu.sign_in')}
                        </a>
                    ) : (
                        <button type="button" class="button small" data-ui="me-retry" onClick={() => void loadMe().catch(() => {})}>
                            {t('web.retry')}
                        </button>
                    )
                }
            >
                {(m) => {
                    const who = () => profile()?.display_name ?? m().account.email;
                    // The count is in the name: the button's label replaces its content, badge included.
                    const label = () =>
                        unread() > 0
                            ? t('web.account.menu_unread', { name: who(), unread: t('web.account.unread', { count: unread() }) })
                            : t('web.account.menu', { name: who() });
                    const face = () => (
                        <>
                            <Avatar name={who()} src={profile()?.avatar} />
                            <span class="account-name">{who()}</span>
                            <span class={`live-dot ${status()}`} aria-hidden="true" />
                            <Show when={unread() > 0}>
                                <span class="badge" aria-hidden="true">
                                    {unread()}
                                </span>
                            </Show>
                        </>
                    );
                    return (
                        <OnIntent
                            load={() => import('./account-menu')}
                            arrows
                            button={(on) => (
                                <button type="button" class="bar-button account-button" aria-label={label()} aria-haspopup="menu" aria-expanded="false" data-ui="menu-trigger" {...on}>
                                    {face()}
                                </button>
                            )}
                        >
                            {(mod, focus) => <mod.AccountMenu me={m()} trigger={face()} label={label()} opened={focus} />}
                        </OnIntent>
                    );
                }}
            </Show>
        </header>
    );
}

let realtime: Promise<typeof import('../app/realtime')> | null = null;

export function Frame(props: { children?: JSX.Element }): JSX.Element {
    // The confirm dialog: open while asking, mounted until it has animated out.
    const [asking, setAsking] = createSignal<{ resolve: (ok: boolean) => void; opener: HTMLElement | null } | null>(null);
    const [open, setOpen] = createSignal(false);
    onConfirmationRequired(
        (opener) =>
            new Promise<boolean>((resolve) => {
                setAsking({ resolve, opener });
                setOpen(true);
            }),
    );
    const done = (ok: boolean) => {
        asking()?.resolve(ok);
        setOpen(false);
    };

    // Who is signed in isn't known when /me failed at boot: ask again on each navigation until it is.
    const location = useLocation();
    createEffect(
        () => location.pathname,
        () => {
            if (me() === undefined) void loadMe().catch(() => {});
        },
    );

    // The realtime socket, while the session acts as a profile; its module loads with the first one.
    createEffect(
        () => me()?.active_profile_id ?? null,
        (profile) => {
            if (!profile && !realtime) return;
            realtime ??= import('../app/realtime');
            void realtime.then((r) => {
                if (!profile) r.stopRealtime();
                else if (me()?.active_profile_id === profile) r.startRealtime({ profile, sessionEnded: async () => !!(await loadMe().catch(() => null)) });
            });
        },
    );

    return (
        <>
            {/* Focus moves here by hand: the router takes in-page links, and the browser's own fragment focus never happens. */}
            <a
                class="skip"
                href="#main"
                onClick={(e) => {
                    e.preventDefault();
                    document.getElementById('main')?.focus();
                }}
            >
                {t('web.skip')}
            </a>
            <Bar />
            <main id="main" tabindex="-1">
                {props.children}
            </main>
            <Show when={asking()}>
                {(a) => (
                    <Loading>
                        <ConfirmDialog
                            open={open()}
                            finalFocus={a().opener}
                            done={done}
                            settled={(isOpen) => {
                                if (!isOpen) setAsking(null);
                            }}
                        />
                    </Loading>
                )}
            </Show>
            <Show when={wanted()}>
                <Loading>
                    <Toasts listen={listen} closeLabel={t('web.close')} />
                </Loading>
            </Show>
        </>
    );
}
