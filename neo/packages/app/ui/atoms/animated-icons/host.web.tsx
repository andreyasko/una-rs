'use client'

import { useEffect, useState, useSyncExternalStore, type ComponentType } from 'react';
import { animatedIcons } from 'app/customization/animated-icons';
import { IconFromSet } from 'app/ui/atoms/iconset';
import type { IconCoreProps } from 'app/ui/atoms/icon';
import type { AnimatedIconComponent } from './types';
import { engineProps } from './engine-props';
import { isAnimatedIconComponent, isAnimatedIconSpec, isLazyAnimatedIcon, loadAnimatedIcon } from './lazy';
import { LegacyAnimatedIcon } from './legacy-icon';

/**
 * Web host. Everything in this file is in the page's first chunk, so it stays small: the engine, the default
 * xymbols icons and the alias data load in one chunk of their own once the page is idle after hydration (or on the first pointer or
 * focus move, whichever comes first). Until then, and for names without an animated icon, `Icon` draws the
 * static mask, which has the same geometry, so the swap moves nothing.
 */

type Runtime = typeof import('./runtime.web');

const registry = animatedIcons as Record<string, unknown>;
let runtime: Runtime | null = null;
let version = 0;
let loadStarted = false;
let loadScheduled = false;
const listeners = new Set<() => void>();
/** Icon per name once known; null when the name has no animated icon. */
const icons = new Map<string, AnimatedIconComponent | null>();
const pending = new Set<string>();

const emit = () => {
    version += 1;
    listeners.forEach((listener) => listener());
};
const subscribe = (listener: () => void) => {
    listeners.add(listener);
    return () => { listeners.delete(listener); };
};
const getVersion = () => version;
/** Hydration renders what the server rendered: the static icon. */
const getServerVersion = () => 0;

function loadRuntime() {
    if (loadStarted) return;
    loadStarted = true;
    // The default icons' loaders (default/animated-icons.web.ts) name the same chunk, so they are fetched with
    // the engine and the swap waits for one round trip, not two.
    import(/* webpackChunkName: "animated-icons" */ './runtime.web').then(
        (module) => { runtime = module; emit(); },
        () => {} // stays static
    );
}

function scheduleRuntime() {
    if (loadScheduled || typeof window === 'undefined') return;
    loadScheduled = true;
    const events = ['pointerover', 'focusin'] as const;
    let idle: number | undefined;
    const go = () => {
        events.forEach((type) => window.removeEventListener(type, go, true));
        if (idle !== undefined) (window.cancelIdleCallback ?? window.clearTimeout)(idle);
        loadRuntime();
    };
    events.forEach((type) => window.addEventListener(type, go, { capture: true, passive: true }));
    idle = window.requestIdleCallback ? window.requestIdleCallback(go, { timeout: 4000 }) : window.setTimeout(go, 2000);
}

type Resolved =
    | { kind: 'icon'; icon: AnimatedIconComponent }
    | { kind: 'component'; Component: ComponentType<any> }
    | null
    | undefined;

/** What `name` animates with: undefined while unknown (engine, lazy entry or spec still loading), null for nothing. */
function resolve(name: string): Resolved {
    const direct = registry[name];
    // A legacy component a fork registered draws at once, as it always did.
    if (typeof direct === 'function') return { kind: 'component', Component: direct as ComponentType<any> };
    if (!runtime) return undefined;
    const key = runtime.animatedIconKey(registry, name);
    const value = key ? registry[key] : null;
    if (typeof value === 'function') return { kind: 'component', Component: value as ComponentType<any> };
    if (isAnimatedIconComponent(value)) return { kind: 'icon', icon: value };
    if (!isLazyAnimatedIcon(value) && !isAnimatedIconSpec(value)) return null;
    if (icons.has(name)) {
        const icon = icons.get(name);
        return icon ? { kind: 'icon', icon } : null;
    }
    if (!pending.has(name)) {
        pending.add(name);
        loadAnimatedIcon(value).then(
            (icon) => { icons.set(name, icon); emit(); },
            () => { icons.set(name, null); emit(); }
        );
    }
    return undefined;
}

export function findAnimatedIcon(name: string): unknown {
    // The registry and aliases are only known once the runtime has loaded; the host decides then.
    return name;
}

export function AnimatedIconHost(props: IconCoreProps) {
    const current = useSyncExternalStore(subscribe, getVersion, getServerVersion);
    const icon = typeof props.icon === 'string' ? props.icon : '';
    const resolved = current > 0 || typeof registry[icon] === 'function' ? resolve(icon) : undefined;
    // Drawn statically first (hydration, or before the engine loaded): the swap fades the active fill in.
    const [startedStatic] = useState(() => !resolved);

    useEffect(() => {
        scheduleRuntime();
    }, []);

    if (resolved?.kind === 'component')
        return <LegacyAnimatedIcon {...props} Component={resolved.Component} />;
    if (resolved?.kind !== 'icon' || !runtime) {
        // Until then: the inline Lucide copy where web has one (no mask request), else the mask.
        const Inline = props.InlineIcon;
        if (Inline)
            return <Inline width={props.width || props.size} height={props.height || props.size} color={props.color} strokeWidth={props._strokeWidth} className={props.cleanedClassName} />;
        return <IconFromSet {...props} animatedIcon={null} />;
    }

    const engine = engineProps(props);
    // As the static icon: a `text-*` class wins over `color`.
    const color = /\b(?:dark:)?text-/.test(engine.className) ? undefined : engine.color;
    const Engine = runtime.AnimatedLucideIcon;
    return <Engine {...engine} color={color} drawing={resolved.icon} swapped={startedStatic} />;
}
