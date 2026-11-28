import type { AnimatedIconComponent, AnimatedIconScenes } from './types';

export type AnimatedLucideIconProps = {
    /** The xymbols animated icon to draw. */
    drawing: AnimatedIconComponent;
    size?: number | string;
    width?: number | string;
    height?: number | string;
    /** A fixed tint (the native tab bar); otherwise the icon takes `currentColor` from its `text-*` class. */
    color?: string;
    strokeWidth?: number;
    className?: string;
    active?: boolean;
    /** Native press feedback; web reads `:active` on the row. */
    pressed?: boolean;
    scenes?: AnimatedIconScenes;
    style?: unknown;
    [key: string]: unknown;
};

/** Stroke width as the static icon draws it (/lucide/<stroke>/ masks): integer 1–64, anything else is 2. */
export function iconStrokeWidth(strokeWidth: unknown): number {
    const num = Number(strokeWidth);
    return Number.isInteger(num) && num > 0 && num <= 64 ? num : 2;
}

/** NEO's `icon-scene-*` scenes as xymbols names them: `draw` is xymbols' `motion`. */
export const xymbolsScenes = (scenes: AnimatedIconScenes | undefined) => ({
    fill: scenes?.fill !== false,
    motion: scenes?.draw !== false,
});
