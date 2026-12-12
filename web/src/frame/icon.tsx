/** A Lucide icon by the name a menu item or page header carries; a dot for one this build doesn't have. */
import type { JSX } from '@solidjs/web';
import { ALIASES, ICONS } from './icons.gen';

export function Icon(props: { name?: string | null }): JSX.Element {
    const inner = () => ICONS[ALIASES[props.name ?? ''] ?? props.name ?? ''] ?? '<circle cx="12" cy="12" r="3"/>';
    return <svg class="icon" viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" innerHTML={inner()} />;
}
