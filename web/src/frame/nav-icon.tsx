/**
 * The one icon renderer, with the navigation's own icons (icons.gen.ts): what the seeded menus of the sidebar and the
 * phone bar name, which every first visit draws. The rest of the set (icons-more.gen.ts) comes with frame/icon.tsx,
 * which everything but the navigation takes `Icon` from, so nothing else ever draws before its icon is here. Only a
 * menu item a site gave one of those asks for it from here: its box stays empty until the set comes, rather than
 * showing the dot of a name no set has, which would then turn into another icon.
 */
import { createSignal } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { patient } from '../app/chunks';
import { ALIASES, ICONS } from './icons.gen';

let more: Record<string, string> | undefined;
/** Tells what was drawn without the rest of the set that it came. */
const [came, setCame] = createSignal(false);
/** The rest of the set, from frame/icon.tsx as it loads. */
export const adopt = (icons: Record<string, string>) => ((more = icons), void setCame(true));

let asked = false;
const ask = () => {
    if (asked) return;
    asked = true;
    patient(() => import('./icon'))().catch(() => (asked = false));
};

const named = (name: string) => ICONS[ALIASES[name] ?? name] ?? more?.[ALIASES[name] ?? name];
const inner = (name: string, or: string) => {
    const own = named(name);
    if (own !== undefined) return own;
    // The rest isn't here, and may have it. `came` is read before asking, so the icon is drawn again once it is.
    if (name && !more && !came()) return ask(), '';
    return named(or) ?? '<circle cx="12" cy="12" r="3"/>';
};

/** A Lucide icon by the name a menu item or page header carries; `or`, else a dot, for one this build doesn't have. */
export function Icon(props: { name?: string | null; or?: string }): JSX.Element {
    return <svg class="icon" viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" innerHTML={inner(props.name ?? '', props.or ?? '')} />;
}
