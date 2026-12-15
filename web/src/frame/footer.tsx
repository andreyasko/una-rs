/**
 * The site's footer under every page, as UNA's `sys_footer` and NEO's
 * `MenuFooter` draw it: the footer menu's links and words at the start,
 * then the copyright line and the tools (the language, the UNA logo). The
 * menu and how much of it the viewer sees are the navigation's (`GET
 * /layout/navigation`'s `footer` and `footer_style`, Studio's Navigation):
 *
 * - `full`, guests' by default: the site's mark and name over the links, as
 *   a visitor meets the site;
 * - `compact`, members' by default: one quiet line, as the account menu
 *   repeats the links;
 * - `none`: no footer.
 *
 * A page that loads more as it is scrolled marks its list (`data-endless`
 * while there is more to load), and a screen that fills the window (the
 * messenger) marks itself `data-footer="off"`: app.css hides the footer
 * then, so it is never a target that runs away; it shows once the list
 * ends. The page and the footer fill the window below the top bar
 * (app.css's `.shell`, as UNA's `.bx-main` and NEO's page), so on a short
 * page the footer sits at the window's bottom. On the page the app boots
 * with, the footer waits until the page has stopped growing (`settle`), so
 * blocks that come late don't push a footer in view down. A guest's page
 * una-rs rendered is already whole and shows it at once (the frame says so);
 * a member's is drawn over the guests' HTML it came in, so it waits too.
 *
 * Plain HTML, the same markup as una-rs's guest pages
 * (`crates/una-web/templates/frame.html`), so nothing changes as the app
 * takes over. The language opens the display settings (`display.tsx`),
 * whose code loads on intent.
 */
import { createSignal, For, onSettled, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { has, languages, catalog, t } from '../app/i18n';
import type { FooterStyle, NavItem, NavLink } from '../app/navigation';
import { branding } from '../app/site';
import { OnIntent } from './intent';
import { hrefOf, isExternal, labelOf } from './links';

const Globe = () => (
    <svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M12 2a10 10 0 1 0 0 20 10 10 0 1 0 0-20M2 12h20M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10" />
    </svg>
);

/** Whether the page the app booted with has stopped growing (`settle`), once per boot. */
const [settled, setSettled] = createSignal(false);
/** Quiet for this long after the page last changed size, with nothing in it loading, the footer comes; after `LATEST` whatever. */
const QUIET_MS = 400;
const LATEST_MS = 4000;

/** Watches `#main` until it stops changing size, once per boot. */
function settle(): (() => void) | undefined {
    const main = document.getElementById('main');
    if (settled() || !main || typeof ResizeObserver === 'undefined') {
        setSettled(true);
        return undefined;
    }
    let quiet: ReturnType<typeof setTimeout> | undefined;
    const done = () => (setSettled(true), stop());
    // Quiet is no change for QUIET_MS with a page drawn and nothing in it still loading (aria-busy: a page asked for,
    // a section's chunk, a feed's next page).
    const loading = () => !main.firstElementChild || !!main.querySelector('[aria-busy="true"]');
    const wait = () => {
        clearTimeout(quiet);
        quiet = setTimeout(() => (loading() ? wait() : done()), QUIET_MS);
    };
    const watch = new ResizeObserver(wait);
    const latest = setTimeout(done, LATEST_MS);
    const stop = () => (watch.disconnect(), clearTimeout(quiet), clearTimeout(latest));
    watch.observe(main);
    return stop;
}

/** The copyright line: the item's words with this year and the site's name. */
export function copyrightOf(link: NavLink & { owner?: string }): string {
    const args = { year: new Date().getFullYear(), owner: link.owner ?? branding()?.name ?? '' };
    if (link.label_key && has(link.label_key)) return t(link.label_key, args);
    return link.label.replace('{year}', String(args.year)).replace('{owner}', args.owner);
}

/** The screens UNA's "Hidden on" names for the item: CSS leaves it out there, as una-rs's guest pages do. */
const hiddenOn = (link: NavLink) => ((link.hidden_on as string[] | undefined) ?? []).join(' ') || undefined;

/** A link or words of the footer's start. */
function Item(props: { link: NavLink }): JSX.Element {
    const href = () => hrefOf(props.link);
    return (
        <Show when={href()} fallback={<span data-hidden-on={hiddenOn(props.link)}>{labelOf(props.link)}</span>}>
            {(h) => (
                <a href={h()} data-hidden-on={hiddenOn(props.link)} target={isExternal(props.link) ? '_blank' : undefined} rel={isExternal(props.link) ? 'noopener noreferrer' : undefined}>
                    {labelOf(props.link)}
                </a>
            )}
        </Show>
    );
}

/** The language, while the site serves two or more: the display settings, where it is chosen with the theme. */
function Language(props: { link: NavLink; compact: boolean }): JSX.Element {
    // The quiet line's own size: a mini button beside 12 px words, a small one in the full footer.
    const name = () => languages()?.languages.find((l) => l.locale === catalog()?.locale)?.title ?? labelOf(props.link);
    const face = () => (
        <>
            <Globe />
            <span>{name()}</span>
        </>
    );
    const label = () => `${labelOf(props.link)}: ${name()}`;
    return (
        <OnIntent
            load={() => import('./display')}
            button={(on) => (
                <button type="button" class={props.compact ? 'button ghost mini' : 'button ghost small'} data-ui="footer-language" aria-label={label()} aria-haspopup="dialog" aria-expanded="false" {...on}>
                    {face()}
                </button>
            )}
        >
            {(m) => <m.Display trigger={face()} label={label()} opened triggerClass={props.compact ? 'button ghost mini' : 'button ghost small'} side="top" align="end" languageFirst />}
        </OnIntent>
    );
}

/** The footer for `style`, from the footer menu's items (`items`); the frame's waits for its page to settle (`settle`). */
export function SiteFooter(props: { style: FooterStyle; items: NavItem[]; settle?: boolean }): JSX.Element {
    // Only the frame's footer waits, and not on a guest's page una-rs rendered; the /ui specimens are drawn at once.
    onSettled(() => (props.settle ? settle() : undefined));
    const items = (): NavLink[] => props.items;
    const kind = (l: NavLink) => (l.target as { type: string; action?: string }).type;
    const action = (l: NavLink) => (l.target as { action?: string }).action;
    const start = () => items().filter((l) => ['route', 'url', 'text'].includes(kind(l)) || (kind(l) === 'action' && hrefOf(l) !== null));
    const copyright = () => items().find((l) => kind(l) === 'copyright');
    const language = () => items().find((l) => kind(l) === 'action' && action(l) === 'switch_language' && ((l as { locales?: string[] }).locales?.length ?? 0) > 1);
    const powered = () => items().find((l) => kind(l) === 'powered_by');
    return (
        <Show when={props.style !== 'none' && items().length > 0}>
            <footer class="site-footer" data-style={props.style} data-ui="site-footer" data-settling={props.settle && !settled() ? '' : undefined}>
                <div class="site-footer-inner">
                    <Show when={props.style === 'full'}>
                        <a class="brand site-footer-brand" href="/">
                            <span class="brand-mark" aria-hidden="true" />
                            <span class="brand-name">{branding()?.name ?? ''}</span>
                        </a>
                    </Show>
                    <nav class="site-footer-links" aria-label={t('web.footer.label')}>
                        <For each={start()}>{(link) => <Item link={link} />}</For>
                    </nav>
                    <div class="site-footer-meta">
                        <Show when={copyright()}>{(c) => <small class="site-footer-copyright">{copyrightOf(c())}</small>}</Show>
                        <Show when={language()}>{(l) => <Language link={l()} compact={props.style === 'compact'} />}</Show>
                        <Show when={powered()}>
                            {(p) => (
                                <a class="site-footer-powered" href="https://unacms.com" target="_blank" rel="noopener noreferrer">
                                    <span class="site-footer-una" aria-hidden="true" />
                                    {labelOf(p())}
                                </a>
                            )}
                        </Show>
                    </div>
                </div>
            </footer>
        </Show>
    );
}
