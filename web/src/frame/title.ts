/**
 * The page's name in the tab ("Settings · Site", WCAG 2.4.2), and where
 * focus goes when the route changes: every page calls `useTitle` once its
 * heading is known. After a navigation (not on the first load) focus moves
 * to the page's `h1`, so a screen reader reads the new page and the next Tab
 * starts from it; a field the page focused itself keeps focus.
 *
 * A member's unread notifications and conversations with unread messages
 * lead the title together, "(3) Home · Site", as the stream's badges count
 * them: a tab in the background says there is something new without a
 * sound or a poll.
 */
import { createEffect } from 'solid-js';
import { badges } from '../app/live';
import { useLocation } from '../app/router';
import { branding } from '../app/site';

/** The path the last title was set for: null until the first page names itself. */
let titled: string | null = null;

/** `whole`: the title names the site already ("Welcome to UNA"), so the site's name isn't added after it. */
export function useTitle(title: () => string | null | undefined, whole = false) {
    const location = useLocation();
    createEffect(
        () => [title(), branding()?.name ?? '', (badges().notifications ?? 0) + (badges().messages ?? 0)] as const,
        {
            effect: ([page, site, unread]) => {
                // A page that can't name itself yet (or whose child names it) leaves the title alone.
                if (page == null) return;
                const name = page && page !== site ? (whole ? page : `${page} · ${site}`) : site;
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

function focusHeading() {
    const active = document.activeElement;
    if (active instanceof HTMLInputElement || active instanceof HTMLTextAreaElement || active instanceof HTMLSelectElement) return;
    const h = document.querySelector<HTMLElement>('main h1');
    if (!h) return;
    h.tabIndex = -1;
    h.focus({ preventScroll: true });
}
