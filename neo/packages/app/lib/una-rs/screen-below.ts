/**
 * The page under an item on native (`/posts`, without its query) and how to return to it as it was
 * left, or `null` when there is none. An item opened from a list shows in the page modal over the
 * list's own screen, so closing the modal returns to it; an item pushed on its tab's stack returns
 * by popping it. A place bar link to that page does this rather than opening a second copy without
 * the list's order.
 */
import { useCurrentUserStore } from 'app/context/user';
import { useCloseModal, useModal } from 'app/context/jotai/modal';
import { useCurrentTabPath, useNavigation } from 'app/lib/hooks/router';
import { getScreenPath, useScreenPagePath } from 'app/lib/navigation/screen-page-path';
import type { ScreenBelow } from './screen-below.types';

type StackState = { index: number; routes: { name: string; params?: { url?: string } }[] };

const withoutQuery = (path: string) => path.split('?')[0] ?? path;

export function useScreenBelow(): ScreenBelow | null {
    const navigation = useNavigation() as { getState?: () => StackState | undefined; goBack?: () => void } | null;
    const tab = useCurrentTabPath();
    const user = useCurrentUserStore((store) => store.currentUser);
    const here = useScreenPagePath();
    const modal = useModal();
    const closeModal = useCloseModal();
    if (user === null) return null;
    if (modal.visible) return here ? { path: withoutQuery(here), go: closeModal } : null;
    const state = navigation?.getState?.();
    const below = state && state.index > 0 ? state.routes[state.index - 1] : undefined;
    if (!below || !navigation?.goBack) return null;
    const page = getScreenPath(below.name === 'index' ? tab : `${tab}/page`, below.params?.url, user);
    return page ? { path: withoutQuery(page), go: () => navigation.goBack?.() } : null;
}
