/**
 * The frame every page sits in: a skip link, the top bar (the site, the
 * search that opens the command palette, the account),
 * the main navigation, the page, and the hosts the app shows things in from
 * anywhere: the confirm dialog, the palette and toasts. Above the page, while
 * the account's standing limits it, a notice says why and what to do
 * (`standing.tsx`).
 *
 * The navigation is the site's (`app/navigation.ts`), laid out per screen
 * size for the viewer's audience: vertical, a sidebar that holds the site
 * and the tools in place of the top bar (a drawer the bar opens, on
 * phones); horizontal, the sections in the bar. The phone bar at the bottom
 * is a setting of its own (after the page in the document, so focus meets
 * it where it is drawn, last). Its code (`nav.tsx`) is
 * a lazy chunk the frame asks for at once (budget.mjs counts it as part of
 * the first view); the layout reserves its room meanwhile, so nothing
 * moves when it comes.
 *
 * Everything that comes from UI SDK here loads on intent or when first
 * needed, never with the first load: the account menu and the footer's
 * display tools when pressed (`OnIntent`), the palette when opened, the confirm
 * dialog when a write asks for it, the toast region with the first toast.
 *
 * Under the page, the site's footer (`footer.tsx`), as the viewer's
 * navigation says: full for guests, a quiet line for members, none in
 * Studio, and out of the way while a list loads more as it is scrolled. A
 * member whose navigation runs vertically has no footer: the account menu's
 * foot holds its links and tools.
 *
 * Before there is a catalog (the site didn't answer), the frame is the
 * site's mark and the error screen in the bundle's own words
 * (`app/boot.ts`), with a button that asks again at once.
 */
import { createEffect, createSignal, lazy, Loading, onCleanup, Show } from 'solid-js';
import { useLocation } from '../app/router';
import type { JSX } from '@solidjs/web';
import { onConfirmationRequired, onStandingRefused } from '../app/api';
import { fallbackWords, retryNow } from '../app/boot';
import { failed, patient, pressed, stale } from '../app/chunks';
import { catalog, t } from '../app/i18n';
import { listen, wanted } from '../app/notify';
import { badges, status } from '../app/live';
import { arrangement, folded, navigation, reloadNavigation } from '../app/navigation';
import { screen } from '../app/screen';
import { activeProfile, loadMe, me } from '../app/session';
import { branding } from '../app/site';
import { recall, remember } from '../app/storage';
import { canOpenStudio } from '../app/studio-access';
import { rendered } from '../app/embedded';
import { OnIntent } from './intent';
import { fitSections } from './fit';
import { observeStickyBar } from './sticky';
import { reveal, StandingNotice } from './standing';

// What the frame shows by itself is asked for until it comes; what a press opens, once per press (app/chunks.ts).
const Toasts = lazy(patient(() => import('../ui/toast').then((m) => ({ default: m.Toasts }))));
const Nav = lazy(patient(() => import('./nav').then((m) => ({ default: m.Nav }))));
// Below the fold (app.css gives the page the window's height), so it comes after the first view.
const Footer = lazy(patient(() => import('./footer').then((m) => ({ default: m.SiteFooter }))));
/** Starts loading the navigation chunk before the first frame paints so the rail renders immediately alongside the page. */
export const preloadNav = (): Promise<unknown> => Nav.preload().catch(() => {});
const confirmDialog = pressed(() => import('./confirm'));
const paletteCode = pressed(() => import('./palette'));
/** Starts loading the palette's code as the search field is pointed at or focused; a failure waits for the press. */
const prefetchPalette = () => void paletteCode.get().catch(() => {});
/** Macs open the palette with ⌘K alone: Ctrl+K is their text fields' "delete to the end of the line". */
export const mac = /Mac|iP(hone|ad)/.test(navigator.platform);

/** A picture or the first letter, for a profile. Sized by class: una-rs's CSP allows no inline styles. */
export function Avatar(props: { name: string; src?: string | null; large?: boolean }): JSX.Element {
    return (
        <span class={props.large ? 'avatar large' : 'avatar'} aria-hidden="true">
            {props.src ? <img src={`${props.src}?size=thumb`} alt="" /> : (props.name.trim()[0] ?? '?').toUpperCase()}
        </span>
    );
}

const icon = (d: string) => () => (
    <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true">
        <path d={d} />
    </svg>
);
const Search = icon('m21 21-4.3-4.3M4 11a7 7 0 1 0 14 0 7 7 0 1 0-14 0');
/**
 * The bar's palette button: a magnifier, and Lucide's text-search, which phones show in its place where the sections
 * are hidden (app.css): there the palette is the menu too, its Go to holding them.
 */
const SearchOrMenu = () => (
    <>
        <svg class="glyph-search" viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true">
            <path d="m21 21-4.3-4.3M4 11a7 7 0 1 0 14 0 7 7 0 1 0-14 0" />
        </svg>
        <svg class="glyph-menu" viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="M21 5H3M10 12H3M10 19H3M14 15a3 3 0 1 0 6 0 3 3 0 1 0-6 0M21 19l-1.9-1.9" />
        </svg>
    </>
);
const Bell = icon('M10.3 21a2 2 0 0 0 3.4 0M3.3 15.3A1 1 0 0 0 4 17h16a1 1 0 0 0 .7-1.7C19.4 14 18 12.5 18 8A6 6 0 0 0 6 8c0 4.5-1.4 6-2.7 7.3');

/** The palette: closed (null), or open with what had focus, where focus goes back. */
const [asked, setAsked] = createSignal<{ open: boolean; opener: Element | null } | null>(null);
/** What was typed after ⌘K while the palette's code was still coming: its field starts with it. */
const [typed, setTyped] = createSignal('');
export { asked, setAsked, typed, setTyped };
export const openPalette = () => {
    setTyped('');
    setAsked({ open: true, opener: document.activeElement });
    // Its code didn't come: closed again, so what is typed isn't held for a field that never shows.
    paletteCode.get().catch(() => (closePalette(), failed()));
};
/** Closes it; once it has animated out it is gone, so the next opens empty, with what the viewer may open then. */
export function closePalette() {
    setAsked({ open: false, opener: asked()?.opener ?? null });
    setTimeout(() => asked()?.open === false && setAsked(null), 400);
}

/** The site's mark (UNA's by default) and its name; a site's own logo replaces both, drawn by CSS from brand.ts (app.css). */
const Brand = () => (
    <a class="brand" href="/">
        <span class="brand-mark" aria-hidden="true" />
        <span class="brand-name">{branding()?.name ?? ''}</span>
    </a>
);

const LogIn = icon('M15 3h4a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2h-4M10 17l5-5-5-5M15 12H3');
const PanelOpen = icon('M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2zM9 3v18M14 9l3 3-3 3');

/** The drawer of the navigation on phones (frame/drawer.tsx): its code comes with the first press of its button. */
const drawerCode = pressed(() => import('./drawer'));
const [drawer, setDrawer] = createSignal<boolean | null>(null);

/**
 * Search, the notifications and the account: in the top bar as icon buttons, or at the sidebar's foot as its rows
 * (`place="rail"`), with their words, opening upward; there Create's room is under Search, where there's something to
 * make (the button comes with the sidebar's edge, rail-edge.tsx). One place at a time, so each control is in the page once.
 * The display settings (language, theme, accessibility) are the footer's and the account menu's, as UNA's and
 * NEO's (frame/display-tools.tsx).
 */
function Tools(props: { place: 'bar' | 'rail' }): JSX.Element {
    const rail = props.place === 'rail';
    const row = 'u-tab nav-item';
    const side = rail ? ('top' as const) : undefined;
    const align = rail ? ('start' as const) : undefined;
    const profile = () => activeProfile();
    const unread = () => badges().notifications ?? 0;
    const labelled = (glyph: JSX.Element, words: string, extra?: JSX.Element, wordsClass = 'nav-label') => (
        <>
            <span class="nav-icon">
                {glyph}
                {extra}
            </span>
            <span class={wordsClass}>{words}</span>
        </>
    );
    return (
        <>
            <button
                type="button"
                class={rail ? row : 'button search-button'}
                data-ui="palette-open"
                aria-haspopup="dialog"
                aria-keyshortcuts={mac ? 'Meta+K' : 'Control+K'}
                aria-label={t('web.palette.open')}
                title={rail ? t('web.palette.open') : undefined}
                onPointerEnter={prefetchPalette}
                onFocus={prefetchPalette}
                onClick={openPalette}
            >
                <Show
                    when={!rail}
                    fallback={labelled(<Search />, t('web.palette.open'))}
                >
                    <SearchOrMenu />
                    <span class="search-text" aria-hidden="true">
                        {t('web.palette.open')}
                    </span>
                    <kbd class="search-key" dir="ltr" aria-hidden="true">
                        {mac ? '⌘K' : 'Ctrl K'}
                    </kbd>
                </Show>
            </button>
            <Show when={rail}>
                {/* Before the menus are known a member's is kept too, as nearly every site gives them something to make. */}
                <div class="rail-create-slot" data-ui="create-slot" hidden={navigation() ? !navigation()!.add?.items.length : !me()} />
            </Show>
            <Show
                when={me()}
                fallback={
                    // Undefined: /me failed (a restart, the network), so who is signed in isn't known; not a guest.
                    me() === null ? (
                        <a class={rail ? row : 'button primary'} href="/sign-in" data-ui="sign-in-link" title={rail ? t('menu.sign_in') : undefined}>
                            {rail ? labelled(<LogIn />, t('menu.sign_in')) : t('menu.sign_in')}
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
                    const face = () =>
                        rail ? (
                            labelled(<Avatar name={who()} src={profile()?.avatar} />, who(), <span class={`live-dot ${status()}`} aria-hidden="true" />, 'nav-label account-name')
                        ) : (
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
                    // The bell: the unread count, and the latest few in a popover whose code its press loads (notifications/quick.tsx).
                    const bellLabel = () => (unread() > 0 ? t('web.account.unread', { count: unread() }) : t('page.notifications'));
                    const count = () => (
                        <Show when={unread() > 0}>
                            <span class={rail ? 'badge nav-count' : 'badge'} aria-hidden="true" data-ui="bell-count">
                                {unread() > 99 ? '99+' : unread()}
                            </span>
                        </Show>
                    );
                    const bell = () =>
                        rail ? (
                            labelled(<Bell />, t('page.notifications'), count())
                        ) : (
                            <>
                                <Bell />
                                {count()}
                            </>
                        );
                    return (
                        <>
                            <Show when={m().active_profile_id}>
                                <OnIntent
                                    load={() => import('../notifications/quick')}
                                    button={(on) => (
                                        <button type="button" class={rail ? row : 'button ghost icon bell-button'} aria-label={bellLabel()} title={rail ? bellLabel() : undefined} aria-haspopup="dialog" aria-expanded="false" data-ui="bell-trigger" {...on}>
                                            {bell()}
                                        </button>
                                    )}
                                >
                                    {(mod) => <mod.Quick trigger={bell()} label={bellLabel()} triggerClass={rail ? 'u-tab nav-item' : 'button ghost icon bell-button'} side={side} align={align} />}
                                </OnIntent>
                            </Show>
                            <OnIntent
                                load={() => import('./account-menu')}
                                arrows
                                button={(on) => (
                                    <button type="button" class={rail ? row : 'button ghost account-button'} aria-label={label()} title={rail ? who() : undefined} aria-haspopup="menu" aria-expanded="false" data-ui="menu-trigger" {...on}>
                                        {face()}
                                    </button>
                                )}
                            >
                                {(mod, focus) => <mod.AccountMenu me={m()} items={navigation()?.account.items ?? []} trigger={face()} label={label()} opened={focus} triggerClass={rail ? 'u-tab nav-item' : 'button ghost account-button'} side={side} align={align} />}
                            </OnIntent>
                        </>
                    );
                }}
            </Show>
        </>
    );
}

/**
 * The top bar: the site, the menu where the navigation runs horizontally (`sections`), and the tools where no
 * sidebar holds them. On phones whose navigation runs vertically it starts with the button of the drawer.
 */
/** The bar's width: the site's choice for this viewer, or, until the navigation comes, guests' column as their page's
 * HTML drew it and members' full width. */
const headerWidth = () => navigation()?.header_width ?? (me() === null ? 'contained' : 'full');

function Bar(props: { sections: boolean; menuButton: boolean; tools: boolean }): JSX.Element {
    const [barEl, setBarEl] = createSignal<HTMLElement | undefined>(undefined);
    let stopSticky: (() => void) | undefined;
    let stopFit: (() => void) | undefined;
    let menu: HTMLButtonElement | undefined;
    createEffect(barEl, (el) => {
        stopSticky?.();
        stopFit?.();
        stopSticky = el ? observeStickyBar(el) : undefined;
        stopFit = el ? fitSections(el) : undefined;
    });
    onCleanup(() => {
        stopSticky?.();
        stopFit?.();
    });
    return (
        <header class="bar" ref={setBarEl} data-width={headerWidth()}>
            <Show when={props.menuButton}>
                <button
                    ref={menu}
                    type="button"
                    class="button ghost icon nav-drawer-open"
                    data-ui="drawer-open"
                    aria-label={t('web.nav.menu')}
                    aria-haspopup="dialog"
                    aria-expanded={drawer() === true ? 'true' : 'false'}
                    onPointerEnter={() => void drawerCode.get().catch(() => {})}
                    onClick={() => void drawerCode.get().then(() => setDrawer(true), failed)}
                >
                    <PanelOpen />
                </button>
            </Show>
            <Brand />
            <Show when={props.sections}>
                <Loading>
                    <Nav slot="sections" />
                </Loading>
            </Show>
            <span class="grow" />
            <Show when={props.tools}>
                <Tools place="bar" />
            </Show>
            <Show when={drawer() !== null && drawerCode.mod()}>
                {(m) => {
                    const Drawer = m().Drawer;
                    return (
                        <Loading>
                            <Drawer open={drawer() === true} brand={<Brand />} finalFocus={menu ?? null} onOpenChange={(open: boolean) => setDrawer(open)} />
                        </Loading>
                    );
                }}
            </Show>
        </header>
    );
}

/**
 * No catalog: the site didn't answer. The bundle's words, in their own
 * language (the page's too, as no catalog has set it), announced as an
 * alert, and a button that asks again now.
 */
function Offline(): JSX.Element {
    const w = fallbackWords();
    document.documentElement.lang = w.lang;
    // Gone, as the words came: focus, which was on its button, goes to the page rather than nowhere.
    onCleanup(() => queueMicrotask(() => document.activeElement === document.body && document.getElementById('main')?.focus()));
    return (
        <>
            <header class="bar">
                <Brand />
            </header>
            <main id="main" class="page narrow empty-state" data-ui="offline">
                <div role="alert">
                    <h1>{w.title}</h1>
                    <p class="muted">{w.text}</p>
                </div>
                <div class="actions center">
                    <button type="button" class="button primary" data-ui="offline-retry" onClick={retryNow}>
                        {w.retry}
                    </button>
                </div>
            </main>
        </>
    );
}

let realtime: Promise<typeof import('../app/realtime')> | null = null;

// The confirm dialog: open while asking, mounted until it has animated out (confirm.tsx's ConfirmHost).
const [confirming, setConfirming] = createSignal<{ resolve: (ok: boolean) => void; opener: HTMLElement | null } | null>(null);
const [confirmOpen, setOpen] = createSignal(false);
export { confirming, setConfirming, confirmOpen };
/** The person's answer: the write goes on (or not), and the dialog animates out. */
export const confirmDone = (ok: boolean) => {
    confirming()?.resolve(ok);
    setOpen(false);
};

export function Frame(props: { children?: JSX.Element }): JSX.Element {
    onConfirmationRequired(
        (opener) =>
            new Promise<boolean>((resolve) => {
                // The dialog's code didn't come: not confirmed, said in a toast; the write's next press asks again.
                confirmDialog.get().then(
                    () => (setConfirming({ resolve, opener }), setOpen(true)),
                    () => (resolve(false), failed()),
                );
            }),
    );

    // A write refused for the account's standing: the notice says why, and /me is asked again, as the refusal may be
    // news (suspended since the page loaded).
    onStandingRefused(() => {
        if (!me()) return;
        void loadMe().catch(() => {});
        reveal();
    });

    // Who is signed in isn't known when /me failed at boot: ask again on each navigation until it is.
    const location = useLocation();
    createEffect(
        () => location.pathname,
        () => {
            if (me() === undefined) void loadMe().catch(() => {});
        },
    );

    // Each menu is the viewer's (`visible_to`): asked again when who is signed in, or as whom, changes.
    let viewer: string | undefined;
    createEffect(
        () => (me() === undefined ? undefined : `${me()?.account.id ?? ''}/${me()?.active_profile_id ?? ''}`),
        (who) => {
            if (who !== undefined && viewer !== undefined && who !== viewer) void reloadNavigation();
            if (who !== undefined) viewer = who;
        },
    );

    // The realtime socket, while the session acts as a profile; its module loads with the first one.
    createEffect(
        () => me()?.active_profile_id ?? null,
        (profile) => {
            if (!profile && !realtime) {
                // A guest's pages have no service worker: one a member's session left (it ended elsewhere) goes, and so
                // does a store a sign-out couldn't remove yet (app/local.ts).
                if (me() === null && (navigator.serviceWorker?.controller || recall('una.wipe')))
                    void import('../app/local').then((l) => Promise.all([l.sessionGone(), l.wipePending()]), () => {});
                return;
            }
            realtime ??= patient(() => import('../app/realtime'))();
            void realtime.then((r) => r.follow(profile));
        },
    );

    const inStudio = () => (location.pathname === '/studio' || location.pathname.startsWith('/studio/')) && canOpenStudio(me());
    // How the navigation runs on this screen size, for this viewer (app/navigation.ts): a sidebar that holds the site
    // and the tools (no top bar), a drawer the top bar opens (phones), or the menu in the top bar.
    const vertical = () => arrangement()[screen()] === 'vertical';
    const sidebar = () => !inStudio() && vertical() && screen() !== 'phone';
    // A member's layout, for index.html's first script: on a reload the server's cached guest page shows first, and
    // drawn with the guests' layout it would flash their bar where the member's sidebar is about to be.
    createEffect(
        () => {
            const who = me();
            if (who === undefined) return undefined;
            const a = arrangement();
            return who ? `${a.desktop},${a.tablet},${a.phone},${a.phone_bar ? '1' : ''}` : null;
        },
        (kept) => {
            if (kept !== undefined) remember('una.nav', kept);
        },
    );
    const phoneBar = () => !inStudio() && arrangement().phone_bar;
    const footer = () => {
        const n = navigation();
        const style = n?.footer_style ?? 'none';
        return n?.footer && n.footer.items.length > 0 && style !== 'none' ? { style, items: n.footer.items } : null;
    };
    return (
        <Show when={catalog()} fallback={<Offline />}>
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
            <Show when={!inStudio() && !sidebar()}>
                <Bar sections={!vertical()} menuButton={vertical()} tools />
            </Show>
            {/* A deploy since this page loaded: the chunks it names are gone, and only a reload brings the new ones (app/chunks.ts). */}
            <Show when={stale()}>
                <div class="new-build" role="alert" data-ui="new-build">
                    {t('web.update.title')}
                    <button type="button" class="button small primary" data-ui="new-build-reload" onClick={() => window.location.reload()}>
                        {t('web.update.reload')}
                    </button>
                </div>
            </Show>
            {/* What limits the account (an unconfirmed email, a profile waiting, a suspension), drawn with the first paint. */}
            <StandingNotice />
            <div
                class="shell"
                data-layout={inStudio() ? 'studio' : sidebar() ? 'rail' : 'top'}
                data-folded={!inStudio() && folded() ? '' : undefined}
                data-studio={inStudio() ? '' : undefined}
                data-phone-bar={phoneBar() ? '' : undefined}
            >
                <Show when={sidebar()}>
                    <Loading fallback={<div class="rail" aria-hidden="true" />}>
                        <Nav slot="rail" head={<Brand />} tools={<Tools place="rail" />} />
                    </Loading>
                </Show>
                <main id="main" tabindex="-1">
                    {props.children}
                </main>
                {/* The site's footer (frame/footer.tsx), the viewer's: none in Studio, or where the site turned it off. A
                    member whose navigation runs vertically has none: the account menu holds its links and tools. */}
                <Show when={!inStudio() && !(me() && vertical()) && footer()}>
                    {(f) => (
                        <Loading>
                            <Footer style={f().style} items={f().items} settle={!!me() || !rendered(location.pathname)} />
                        </Loading>
                    )}
                </Show>
                <Show when={phoneBar()}>
                    <Loading>
                        <Nav slot="bar" />
                    </Loading>
                </Show>
            </div>
            <Show when={asked() && paletteCode.mod()}>
                {(m) => {
                    const Host = m().PaletteHost;
                    return (
                        <Loading>
                            <Host />
                        </Loading>
                    );
                }}
            </Show>
            <Show when={confirming() && confirmDialog.mod()}>
                {(m) => {
                    const Host = m().ConfirmHost;
                    return (
                        <Loading>
                            <Host />
                        </Loading>
                    );
                }}
            </Show>
            <Show when={wanted()}>
                <Loading>
                    <Toasts listen={listen} closeLabel={t('web.close')} />
                </Loading>
            </Show>
        </Show>
    );
}
