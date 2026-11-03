import { ICONS, type IconName } from '@/lib/icons';

/**
 * An app icon, inlined so its animation can play: on hover of the icon, or of
 * any ancestor with the `tile` class (or when that ancestor has keyboard focus).
 * Size it with `size` (pixels) or with classes, for example `size-16 rounded-[15px]`.
 */
export function AppIcon({ name, size, className = '' }: { name: IconName; size?: number; className?: string }) {
    return (
        <span
            aria-hidden="true"
            className={`app-icon block shrink-0 overflow-hidden ${className}`}
            style={size ? { width: size, height: size, borderRadius: size * 0.236 } : undefined}
            // Our own static SVGs, from icons/ through scripts/icons.mjs.
            dangerouslySetInnerHTML={{ __html: ICONS[name] }}
        />
    );
}
