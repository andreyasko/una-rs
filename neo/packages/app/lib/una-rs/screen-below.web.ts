import type { ScreenBelow } from './screen-below.types';

/** The web has no stack under a page: the browser's history is Back's. */
export function useScreenBelow(): ScreenBelow | null {
    return null;
}
