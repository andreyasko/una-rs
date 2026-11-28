'use client'

import { useEffect, useState, type ComponentType } from 'react';
import { animatedIcons } from 'app/customization/animated-icons';
import { IconFromSet } from 'app/ui/atoms/iconset';
import { useIconClassColor } from 'app/ui/atoms/icon-class-color';
import type { IconCoreProps } from 'app/ui/atoms/icon';
import type { AnimatedIconComponent } from './types';
import AnimatedLucideIcon from './animated-lucide-icon';
import { engineProps } from './engine-props';
import { isAnimatedIconComponent, loadAnimatedIcon } from './lazy';
import { LegacyAnimatedIcon } from './legacy-icon';
import { animatedIconKey } from './resolve';

const registry = animatedIcons as Record<string, unknown>;

/** Native: the registry value an icon name animates with (aliases resolved), or null. */
export function findAnimatedIcon(name: string): unknown {
    const key = animatedIconKey(registry, name);
    return key ? registry[key] : null;
}

const loaded = new Map<unknown, AnimatedIconComponent | null>();

/** The icon of a lazy entry or a fork's spec, once loaded; the static icon draws meanwhile. */
function useLoadedIcon(value: unknown) {
    // The loaded icon is kept with its value, so a changed value never shows the previous drawing.
    const [state, setState] = useState<{ value: unknown; icon: AnimatedIconComponent | null } | null>(null);
    useEffect(() => {
        if (value == null || loaded.has(value)) return;
        let alive = true;
        loadAnimatedIcon(value).then(
            (icon) => { loaded.set(value, icon); if (alive) setState({ value, icon }); },
            () => { loaded.set(value, null); }
        );
        return () => { alive = false; };
    }, [value]);
    if (value == null) return undefined;
    return state?.value === value ? state.icon : loaded.get(value);
}

/** Native host: draws the registry value (an xymbols icon at once; a lazy entry or spec once loaded; a legacy component). */
export function AnimatedIconHost(props: IconCoreProps) {
    const value = props.animatedIcon;
    const direct = isAnimatedIconComponent(value) ? value : null;
    const lazyIcon = useLoadedIcon(direct || typeof value === 'function' ? null : value);
    const classColor = useIconClassColor(props.cleanedClassName);
    if (typeof value === 'function')
        return <LegacyAnimatedIcon {...props} Component={value as ComponentType<any>} />;
    const drawing = direct ?? lazyIcon;
    if (!drawing) return <IconFromSet {...props} animatedIcon={null} />;
    const engine = engineProps(props);
    return <AnimatedLucideIcon {...engine} color={props.color || classColor} drawing={drawing} />;
}
