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
 * After the copyright line come the display tools, as UNA's footer and
 * NEO's have them: the language (while the site serves two or more), the
 * theme and the accessibility choices (contrast, motion, compact mode),
 * each a menu whose code loads on intent (`display-tools.tsx`). The account
 * menu's foot holds the same three, so a member reaches them on pages
 * without a footer.
 *
 * Plain HTML, the same markup as una-rs's guest pages
 * (`crates/una-web/templates/frame.html`), so nothing changes as the app
 * takes over.
 */
import { createSignal, For, onSettled, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { has, languages, catalog, t } from '../app/i18n';
import { theme } from '../app/theme';
import type { FooterStyle, NavItem, NavLink } from '../app/navigation';
import { branding } from '../app/site';
import { AccessIcon, GlobeIcon, ThemeIcon } from './display-icons';
import { OnIntent } from './intent';
import { hrefOf, isExternal, labelOf } from './links';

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

/**
 * A display tool (frame/display-tools.tsx), whose menu opens above it and whose code comes on intent: the language
 * by its name while the site serves two or more, the theme by the one in use, and the accessibility choices.
 */
function Tool(props: { tool: 'language' | 'theme' | 'access'; label: string; face: () => JSX.Element; compact: boolean }): JSX.Element {
    // The quiet line's own size: mini controls beside 12 px words, small ones in the full footer. Literal classes,
    // as check-build reads them.
    const words = props.tool === 'language';
    return (
        <OnIntent
            load={() => import('./display-tools')}
            arrows
            button={(on) => (
                <button type="button" class={(words ? (props.compact ? 'button ghost mini' : 'button ghost small') : props.compact ? 'button ghost icon mini' : 'button ghost icon small')} data-ui={`footer-${props.tool}`} aria-label={props.label} title={words ? undefined : props.label} aria-haspopup="menu" aria-expanded="false" {...on}>
                    {props.face()}
                </button>
            )}
        >
            {(m, focus) => <m.ToolMenu tool={props.tool} trigger={props.face()} label={props.label} triggerClass={(words ? (props.compact ? 'button ghost mini' : 'button ghost small') : props.compact ? 'button ghost icon mini' : 'button ghost icon small')} opened={focus} />}
        </OnIntent>
    );
}

/** The tools, after the copyright line and before the UNA logo, as UNA's footer orders them. */
function Tools(props: { language?: NavLink; compact: boolean }): JSX.Element {
    const name = () => languages()?.languages.find((l) => l.locale === catalog()?.locale)?.title ?? '';
    return (
        <span class="site-footer-tools">
            <Show when={props.language}>
                {(l) => (
                    <Tool
                        tool="language"
                        compact={props.compact}
                        label={`${labelOf(l())}: ${name() || labelOf(l())}`}
                        face={() => (
                            <>
                                <GlobeIcon />
                                <span>{name() || labelOf(l())}</span>
                            </>
                        )}
                    />
                )}
            </Show>
            <Tool tool="theme" compact={props.compact} label={`${t('web.display.theme')}: ${t(`web.display.theme.${theme()}`)}`} face={() => <ThemeIcon />} />
            <Tool tool="access" compact={props.compact} label={t('web.display.accessibility')} face={() => <AccessIcon />} />
        </span>
    );
}

/** The footer for `style`, from the footer menu's items (`items`); the frame's waits for its page to settle (`settle`). */
export function SiteFooter(props: { style: FooterStyle; items: NavItem[]; settle?: boolean }): JSX.Element {
    // Only the frame's footer waits, and not on a guest's page una-rs rendered, which is whole already: that boot is
    // settled too, or the next page the app draws would wait for a settling that never comes. The /ui specimens
    // (no `settle`) are drawn at once and leave the frame's alone.
    onSettled(() => (props.settle ? settle() : props.settle === false ? void setSettled(true) : undefined));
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
                        <Tools language={language()} compact={props.style === 'compact'} />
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
