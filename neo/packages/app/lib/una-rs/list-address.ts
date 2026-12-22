/**
 * The address a list's chips and its categories rewrite (docs/list-navigation.md in una-rs). On a
 * native screen it is the page the screen shows, with its query (`/posts?category=7`); a chip sets
 * the screen's `url` in place, so the page is resolved again and the stack gains no screen: Back
 * leaves the list rather than stepping through its orders. The web version is the browser's address.
 */
import { useContext } from 'react';
import { useRouter } from 'app/lib/hooks/router';
import { useScreenPagePath as useScreenPage } from 'app/context/tab-chrome';
import { useScreenPagePath } from 'app/lib/navigation/screen-page-path';

import { TabListAddress } from './list-address-context';
import type { ListAddress } from './list-address.types';

export type { ListAddress };

export function useListAddress(): ListAddress {
    // The screen's own page first: a list under a pushed item must not read the item's address.
    const own = useScreenPage();
    const shown = useScreenPagePath();
    const page = own ?? shown;
    const router = useRouter() as { setParams?: (params: Record<string, string>) => void; replace: (href: string) => void };
    const tab = useContext(TabListAddress);
    if (tab) return tab;
    const [path = '/', query = ''] = page.split('?');
    return {
        path,
        search: new URLSearchParams(query),
        go: (href) => (router.setParams ? router.setParams({ url: href }) : router.replace(href)),
    };
}
