import type { CSSProperties } from 'react';
import { iconStrokeWidth, xymbolsScenes, type AnimatedLucideIconProps } from './animated-lucide-icon.types';

/**
 * Web engine: an xymbols animated icon (`xymbols-react/animated/<name>`) in the static /lucide/* mask's box,
 * so the swap moves nothing. xymbols plays the motion with the Web Animations API while the row (its `group`
 * class, else the icon) is hovered or keyboard-focused, never for touch and not under reduced motion.
 * `data-active` gives the fill and active shapes, and the row's `:active` presses the icon to 0.96 (the
 * styles xymbols injects once per document). Nothing here re-renders on hover.
 */
export default function AnimatedLucideIcon({
    drawing: Drawing,
    size,
    width,
    height,
    color,
    strokeWidth,
    className,
    active,
    pressed: _pressed,
    scenes,
    style,
    swapped,
    ...rest
}: Readonly<AnimatedLucideIconProps & { swapped?: boolean }>) {
    const w = width || size || 24;
    const h = height || size || 24;
    const px = (v: number | string) => (typeof v === 'number' ? `${v}px` : v);

    return (
        <Drawing
            width={w}
            height={h}
            strokeWidth={iconStrokeWidth(strokeWidth)}
            className={className}
            active={!!active}
            trigger="group-hover"
            scenes={xymbolsScenes(scenes)}
            focusable="false"
            // Drawn statically first: the active fill fades in rather than appearing.
            data-swapped={swapped ? '' : undefined}
            style={{
                ...(style as CSSProperties | undefined),
                // The static icon's box (iconset.web.tsx), so the swap moves nothing.
                display: 'inline-block',
                width: px(w),
                height: px(h),
                minWidth: px(w),
                minHeight: px(h),
                flexShrink: 0,
                // Strokes and the fill take currentColor, as the mask does.
                ...(color ? { color } : null),
            }}
            {...rest}
        />
    );
}
