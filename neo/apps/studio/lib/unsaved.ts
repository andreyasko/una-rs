'use client';

import { useEffect } from 'react';

/**
 * While `unsaved` is true, asks before the page is left: the browser's own
 * question on closing, reloading or going to another site, and `question`
 * on a link to another page of Studio. Leaving by the browser's Back button
 * isn't asked about: the router has nothing to hold it with.
 */
export function useUnsavedGuard(unsaved: boolean, question: string) {
    useEffect(() => {
        if (!unsaved) return;
        const closing = (event: BeforeUnloadEvent) => {
            event.preventDefault();
            // Older browsers ask only when this is set.
            event.returnValue = '';
        };
        const following = (event: MouseEvent) => {
            if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
            const link = event.target instanceof Element ? event.target.closest<HTMLAnchorElement>('a[href]') : null;
            // A new tab leaves this page as it is; a download leaves nothing.
            if (!link || (link.target && link.target !== '_self') || link.hasAttribute('download')) return;
            const to = new URL(link.href, window.location.href);
            // Another site is the browser's question; the same page is no leaving.
            if (to.origin !== window.location.origin) return;
            if (to.pathname === window.location.pathname && to.search === window.location.search) return;
            if (window.confirm(question)) return;
            event.preventDefault();
            event.stopPropagation();
        };
        window.addEventListener('beforeunload', closing);
        // Before the router sees the click.
        window.addEventListener('click', following, true);
        return () => {
            window.removeEventListener('beforeunload', closing);
            window.removeEventListener('click', following, true);
        };
    }, [unsaved, question]);
}
