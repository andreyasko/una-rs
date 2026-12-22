/**
 * The page's name in the tab ("Settings · Site", WCAG 2.4.2), and where
 * focus goes when the route changes: every page calls `useTitle` once its
 * heading is known. After a navigation (not on the first load) focus moves
 * to the page's `h1`, so a screen reader reads the new page and the next Tab
 * starts from it; a field the page focused itself keeps focus, and so does
 * what the page chose instead (`focusOn`): the link Back returns to, the
 * comments an address names (member/page.tsx).
 *
 * A member's unread notifications and conversations with unread messages
 * lead the title together, "(3) Home · Site", as the stream's badges count
 * them: a tab in the background says there is something new without a
 * sound or a poll.
 */
import { createEffect } from 'solid-js';
import { badges } from '../app/live';
import { useLocation } from '../app/router';
import { t } from '../app/i18n';
import { branding } from '../app/site';

/** The path the last title was set for: null until the first page names itself. */
let titled: string | null = null;

/** The guest home's title, as UNA's home page and the server's <title> (crates/una-web meta.rs): "Welcome to UNA". */
export const welcome = () => {
    const b = branding();
    return b ? t('page.home.welcome', { site: b.name }) : '';
};

export function useTitle(title: () => string | null | undefined) {
    const location = useLocation();
    createEffect(
        () => [title(), branding()?.name ?? '', (badges().notifications ?? 0) + (badges().messages ?? 0)] as const,
        {
            effect: ([page, site, unread]) => {
                // A page that can't name itself yet (or whose child names it) leaves the title alone.
                if (page == null) return;
                // A title that ends with the site's name already ("Welcome to UNA") isn't followed by it again.
                const name = page && !page.endsWith(site) ? `${page} · ${site}` : page || site;
                document.title = unread > 0 ? `(${unread > 99 ? '99+' : unread}) ${name}` : name;
                const path = location.pathname;
                if (titled !== null && titled !== path) queueMicrotask(focusHeading);
                titled = path;
            },
            // The title's source failed (a page moved to one that isn't there): the page's boundary shows
            // that, and the page it shows names itself.
            error: () => {},
        },
    );
}

/** What a page gave focus to after a navigation, in place of its heading. */
let given: HTMLElement | null = null;
/** Gives focus to `el` rather than to the page's heading: the comments an address names, the link Back returns to. */
export function focusOn(el: HTMLElement): void {
    given = el;
    el.focus({ preventScroll: true });
}

function focusHeading() {
    const active = document.activeElement;
    const kept = given;
    given = null;
    if (kept && kept === active) return;
    if (active instanceof HTMLInputElement || active instanceof HTMLTextAreaElement || active instanceof HTMLSelectElement) return;
    const h = document.querySelector<HTMLElement>('main h1');
    if (!h) return;
    h.tabIndex = -1;
    h.focus({ preventScroll: true });
}
