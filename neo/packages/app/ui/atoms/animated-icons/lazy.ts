import type { AnimatedIconComponent, AnimatedIconSpec, LazyAnimatedIconEntry } from './types';
import { fromUnaSpec } from './una-spec';

/**
 * A registry entry whose icon loads on demand. On web the icon draws statically until it has loaded, so its
 * code stays out of the page's first chunk:
 *
 *   MyIcon: lazyAnimatedIcon(() => import('app/customization/animated-icons/my-icon')),
 */
export function lazyAnimatedIcon(load: LazyAnimatedIconEntry['load']): LazyAnimatedIconEntry {
    return { lazyAnimatedIcon: true, load };
}

export function isLazyAnimatedIcon(value: unknown): value is LazyAnimatedIconEntry {
    return !!value && typeof value === 'object' && (value as LazyAnimatedIconEntry).lazyAnimatedIcon === true;
}

export function isAnimatedIconSpec(value: unknown): value is AnimatedIconSpec {
    return !!value && typeof value === 'object' && Array.isArray((value as AnimatedIconSpec).parts);
}

/** An xymbols animated icon (a `forwardRef` object). A plain function is a legacy component (legacy-icon.tsx). */
export function isAnimatedIconComponent(value: unknown): value is AnimatedIconComponent {
    return !!value && typeof value === 'object' && typeof (value as { render?: unknown }).render === 'function';
}

const fromSpecs = new WeakMap<AnimatedIconSpec, Promise<AnimatedIconComponent | null>>();

/** A spec's icon, made once per spec. xymbols' converter loads on first use, so stock NEO never loads it. */
function iconFromSpec(spec: AnimatedIconSpec): Promise<AnimatedIconComponent | null> {
    let icon = fromSpecs.get(spec);
    if (!icon) {
        icon = fromUnaSpec(spec).catch(() => null);
        fromSpecs.set(spec, icon);
    }
    return icon;
}

/**
 * The xymbols icon a registry value draws with: the icon itself, an icon made from a spec, or what a lazy entry
 * resolves to (either of those, or a module whose default export is one). Null when there is none.
 */
export function loadAnimatedIcon(value: unknown): Promise<AnimatedIconComponent | null> {
    if (isAnimatedIconComponent(value)) return Promise.resolve(value);
    if (isAnimatedIconSpec(value)) return iconFromSpec(value);
    if (isLazyAnimatedIcon(value)) {
        return value.load().then((loaded) => {
            const fallback = (loaded as { default?: unknown } | null | undefined)?.default;
            const drawing = isAnimatedIconComponent(loaded) || isAnimatedIconSpec(loaded) ? loaded : fallback;
            return isLazyAnimatedIcon(drawing) ? null : loadAnimatedIcon(drawing);
        });
    }
    return Promise.resolve(null);
}
