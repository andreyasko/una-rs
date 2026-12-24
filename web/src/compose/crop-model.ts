/**
 * The arithmetic of placing a cover in its frame (crop-dialog.tsx): what of the picture is seen, moved and zoomed, and
 * the part of it to keep. In fractions of the picture and of the frame, so it holds whatever size the dialog is drawn
 * at. Checked by scripts/test-crop.mjs.
 */

/** What a cover is cropped to: the room a card gives it (blocks.css, `.group-cover`). */
export const RATIO = 16 / 9;
export const MAX_ZOOM = 4;
/** The widest cover that is sent; a card and a page's header show less. */
export const MAX_WIDTH = 2000;

export type Size = { width: number; height: number };
/** The point of the picture in the middle of the frame, as fractions of it, and how far it is zoomed in. */
export type View = { x: number; y: number; zoom: number };
/** A point of the frame, or a move across it, as fractions of it. */
export type Point = { x: number; y: number };

/** The middle of the picture, as much of it as the frame holds. */
export const START: View = { x: 0.5, y: 0.5, zoom: 1 };

const between = (v: number, low: number, high: number) => Math.min(Math.max(v, low), high);

/** How much of the picture the frame shows, as fractions of it. */
function seen(size: Size, zoom: number): Size {
    const width = Math.min(size.width, size.height * RATIO) / zoom;
    return { width: width / size.width, height: width / RATIO / size.height };
}

/** The nearest view that leaves no part of the frame empty. */
export function held(size: Size, view: View): View {
    const zoom = between(view.zoom, 1, MAX_ZOOM);
    const { width, height } = seen(size, zoom);
    return { x: between(view.x, width / 2, 1 - width / 2), y: between(view.y, height / 2, 1 - height / 2), zoom };
}

/** The picture moved by `by`, as a hand on it does: to the right shows more of its left. */
export function moved(size: Size, view: View, by: Point): View {
    const { width, height } = seen(size, view.zoom);
    return held(size, { ...view, x: view.x - by.x * width, y: view.y - by.y * height });
}

/** Zoomed to `zoom`, what is at the frame's point `at` staying there. */
export function zoomed(size: Size, view: View, zoom: number, at: Point = { x: 0.5, y: 0.5 }): View {
    const to = between(zoom, 1, MAX_ZOOM);
    const before = seen(size, view.zoom);
    const after = seen(size, to);
    return held(size, { x: view.x + (at.x - 0.5) * (before.width - after.width), y: view.y + (at.y - 0.5) * (before.height - after.height), zoom: to });
}

/** What is at the frame's point `at`, brought to the middle. */
export const centred = (size: Size, view: View, at: Point): View => moved(size, view, { x: 0.5 - at.x, y: 0.5 - at.y });

/** Where the whole picture lies, in per cent of the frame that shows its part. */
export function placed(size: Size, view: View): { left: number; top: number; width: number; height: number } {
    const { width, height } = seen(size, view.zoom);
    return { left: (0.5 - view.x / width) * 100, top: (0.5 - view.y / height) * 100, width: 100 / width, height: 100 / height };
}

/** How far the frame is along the picture, in whole per cent: 0 at its left or top edge, 100 at the other, 50 where there is nowhere to go. */
export function along(size: Size, view: View): Point {
    const { left, top, width, height } = placed(size, view);
    const part = (start: number, whole: number) => (whole - 100 < 1e-6 ? 50 : Math.abs(Math.round((start / (100 - whole)) * 100)));
    return { x: part(left, width), y: part(top, height) };
}

/** The part of the picture to keep, in its pixels, and the size to draw it at, never larger than it is. */
export function cut(size: Size, view: View): { from: { x: number; y: number } & Size; to: Size } {
    const part = seen(size, view.zoom);
    const width = part.width * size.width;
    const height = part.height * size.height;
    const to = Math.max(1, Math.round(Math.min(MAX_WIDTH, width)));
    return {
        from: { x: view.x * size.width - width / 2, y: view.y * size.height - height / 2, width, height },
        to: { width: to, height: Math.max(1, Math.round(to / RATIO)) },
    };
}

const KINDS: Record<string, string> = { 'image/jpeg': 'jpg', 'image/webp': 'webp', 'image/png': 'png' };

/** What to draw a cropped picture as: WebP for a kind that may be see-through, else JPEG. */
export const drawnAs = (type: string): string => (/^image\/(png|webp|gif|avif)$/.test(type) ? 'image/webp' : 'image/jpeg');

/** Whether nothing in these pixels (red, green, blue, alpha) is see-through. */
export function opaque(pixels: Uint8ClampedArray): boolean {
    for (let i = 3; i < pixels.length; i += 4) if (pixels[i]! < 255) return false;
    return true;
}

/** The picture's name with the ending of what it was drawn as: a browser that can't write WebP writes PNG. */
export const renamed = (name: string, type: string): string => `${name.replace(/\.[^.]*$/, '') || 'cover'}.${KINDS[type] ?? 'jpg'}`;
