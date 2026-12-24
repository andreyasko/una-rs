/**
 * Places a cover in its 16:9 frame, the shape every card shows it in: dragged, zoomed with the wheel, two fingers or
 * the buttons, or by keyboard (the arrow keys, + and −). A press without a drag brings what was pressed to the middle,
 * for who can't drag. Apply draws the part in the frame and answers it as a file (crop.tsx); Cancel, Escape and the
 * close icon answer nothing. The arithmetic is crop-model.ts.
 */
import { createSignal, onSettled, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { Prompt } from '../ui/dialog';
import { Glyph } from '../ui/glyphs';
import { along, centred, cut, drawnAs, MAX_ZOOM, moved, opaque, placed, renamed, START, zoomed, type Point, type View } from './crop-model';
import './crop.css';

/** Less movement than this is a press, not a drag. */
const SLOP = 5;
/** How far an arrow key moves the picture, as a fraction of the frame; with Shift, five times that. */
const STEP = 0.02;
const ZOOM_STEP = 0.25;
const QUALITY = 0.9;

/** Safari's own event for a trackpad's pinch, which TypeScript's DOM library lacks. */
type Gesture = Event & { scale: number; clientX: number; clientY: number };

/** The part of the picture in the frame, as a file; null when this browser couldn't draw it. */
async function drawn(file: File, picture: HTMLImageElement, view: View): Promise<File | null> {
    const { from, to } = cut({ width: picture.naturalWidth, height: picture.naturalHeight }, view);
    const canvas = document.createElement('canvas');
    canvas.width = to.width;
    canvas.height = to.height;
    const context = canvas.getContext('2d');
    if (!context) return null;
    context.imageSmoothingQuality = 'high';
    context.drawImage(picture, from.x, from.y, from.width, from.height, 0, 0, to.width, to.height);
    const written = (type: string) => new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, type, QUALITY));
    const type = drawnAs(file.type);
    let blob = await written(type);
    // Safari can't write WebP and answers PNG: a photo would be several times as large, and una-rs's copies of it too.
    if (blob && blob.type !== type && opaque(context.getImageData(0, 0, to.width, to.height).data)) blob = await written('image/jpeg');
    return blob && new File([blob], renamed(file.name, blob.type), { type: blob.type });
}

export function CropDialog(props: { file: File; picture: HTMLImageElement; opener: HTMLElement | null; answer: (file: File | null) => void; closed: () => void }): JSX.Element {
    const { file, picture } = props;
    const size = { width: picture.naturalWidth, height: picture.naturalHeight };
    const [open, setOpen] = createSignal(true);
    const [busy, setBusy] = createSignal(false);
    const [wrong, setWrong] = createSignal(false);
    const [shown, setShown] = createSignal<View>(START);
    /** Where an arrow key took it, said by a screen reader; not while it is dragged. */
    const [said, setSaid] = createSignal('');
    // The view as it is now: a signal's new value isn't read back before the next flush, and a pointer moves more often.
    let view = START;
    let applying = false;
    let stage: HTMLDivElement | undefined;
    const show = (next: View) => {
        if (applying) return;
        view = next;
        setShown(next);
    };
    const zoomBy = (step: number) => show(zoomed(size, view, view.zoom + step));
    const least = () => shown().zoom <= 1;
    const most = () => shown().zoom >= MAX_ZOOM;

    const close = (answer: File | null) => {
        props.answer(answer);
        setOpen(false);
    };
    const apply = async () => {
        if (applying) return;
        applying = true;
        setBusy(true);
        setWrong(false);
        const kept = await drawn(file, picture, view).catch(() => null);
        if (kept) return close(kept);
        applying = false;
        setBusy(false);
        setWrong(true);
    };

    const onKeyDown = (e: KeyboardEvent) => {
        if (e.ctrlKey || e.metaKey || e.altKey) return;
        const step = e.shiftKey ? STEP * 5 : STEP;
        const by: Record<string, Point> = { ArrowLeft: { x: -step, y: 0 }, ArrowRight: { x: step, y: 0 }, ArrowUp: { x: 0, y: -step }, ArrowDown: { x: 0, y: step } };
        if (by[e.key]) {
            show(moved(size, view, by[e.key]));
            const { x, y } = along(size, view);
            setSaid(t('web.cover_crop.at', { across: x, down: y }));
        }
        else if (e.key === '+' || e.key === '=') zoomBy(ZOOM_STEP);
        else if (e.key === '-' || e.key === '_') zoomBy(-ZOOM_STEP);
        else return;
        e.preventDefault();
    };

    onSettled(() => {
        const el = stage;
        if (!el) return;
        const at = (e: { clientX: number; clientY: number }): Point => {
            const box = el.getBoundingClientRect();
            return { x: (e.clientX - box.left) / box.width, y: (e.clientY - box.top) / box.height };
        };
        /** The fingers down, each where it was last; a mouse is one. */
        const down = new Map<number, Point>();
        let from: { clientX: number; clientY: number } | null = null;
        const middle = () => {
            const all = [...down.values()];
            const box = el.getBoundingClientRect();
            const [a, b = a] = all;
            return { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2, apart: Math.hypot((a.x - b.x) * box.width, (a.y - b.y) * box.height) };
        };
        const press = (e: PointerEvent) => {
            // A Mac's Ctrl+click is its right click.
            if (e.button !== 0 || (e.pointerType === 'mouse' && e.ctrlKey) || down.size === 2) return;
            el.setPointerCapture(e.pointerId);
            down.set(e.pointerId, at(e));
            // A second finger makes it a pinch: neither is a press.
            from = down.size === 1 ? { clientX: e.clientX, clientY: e.clientY } : null;
        };
        const move = (e: PointerEvent) => {
            if (!down.has(e.pointerId)) return;
            // Let go where the page wasn't told, as in a menu opened meanwhile: it isn't held any more.
            if (e.pointerType === 'mouse' && e.buttons === 0) {
                if (el.hasPointerCapture(e.pointerId)) el.releasePointerCapture(e.pointerId);
                return release(e);
            }
            if (from && Math.hypot(e.clientX - from.clientX, e.clientY - from.clientY) < SLOP) return;
            from = null;
            el.setAttribute('data-dragging', '');
            const before = middle();
            down.set(e.pointerId, at(e));
            const now = middle();
            const next = moved(size, view, { x: now.x - before.x, y: now.y - before.y });
            show(down.size === 2 && before.apart > 0 ? zoomed(size, next, (view.zoom * now.apart) / before.apart, now) : next);
        };
        const release = (e: PointerEvent) => {
            if (!down.delete(e.pointerId)) return;
            if (from && e.type === 'pointerup') show(centred(size, view, at(e)));
            from = null;
            if (!down.size) el.removeAttribute('data-dragging');
        };
        const wheel = (e: WheelEvent) => {
            e.preventDefault();
            const lines = e.deltaMode === WheelEvent.DOM_DELTA_LINE ? 16 : 1;
            // A trackpad's pinch comes as a wheel with Ctrl, in smaller steps.
            show(zoomed(size, view, view.zoom * Math.exp(-e.deltaY * lines * (e.ctrlKey ? 0.01 : 0.002)), at(e)));
        };
        // Safari says a trackpad's pinch its own way, and enlarges the page unless told not to. An iPhone's two fingers
        // come this way as well as through the pointers above, which have them already.
        let start = 1;
        const gesture = (e: Event) => {
            const { type, scale, clientX, clientY } = e as Gesture;
            e.preventDefault();
            if (type === 'gesturestart') start = view.zoom;
            else if (!down.size) show(zoomed(size, view, start * scale, at({ clientX, clientY })));
        };
        for (const type of ['gesturestart', 'gesturechange']) el.addEventListener(type, gesture, { passive: false });
        el.addEventListener('pointerdown', press);
        el.addEventListener('pointermove', move);
        for (const type of ['pointerup', 'pointercancel', 'lostpointercapture'] as const) el.addEventListener(type, release);
        el.addEventListener('wheel', wheel, { passive: false });
    });

    return (
        <Prompt
            open={open()}
            class="cover-crop"
            title={t('web.cover_crop.title')}
            description={t('web.cover_crop.help')}
            closeLabel={t('web.close')}
            initialFocus='[data-ui="cover-crop-stage"]'
            finalFocus={props.opener}
            onDismiss={() => close(null)}
            onSettled={(isOpen) => isOpen || props.closed()}
        >
            <div class="cover-crop-body" data-ui="cover-crop">
                {/* An application, so that a screen reader hands it the arrow keys. */}
                <div ref={(el: HTMLDivElement) => (stage = el)} class="cover-crop-stage" data-ui="cover-crop-stage" role="application" tabindex="0" aria-label={t('web.cover_crop.stage')} onKeyDown={onKeyDown}>
                    <img
                        src={picture.src}
                        alt=""
                        draggable="false"
                        style={(({ left, top, width, height }) => ({ left: `${left}%`, top: `${top}%`, width: `${width}%`, height: `${height}%` }))(placed(size, shown()))}
                    />
                </div>
                <span class="visually-hidden" role="status" data-ui="cover-crop-at">
                    {said()}
                </span>
                <div class="cover-crop-zoom" role="group" aria-label={t('web.cover_crop.zoom')}>
                    <button type="button" class="button icon small" data-ui="cover-crop-out" aria-label={t('web.cover_crop.zoom_out')} aria-disabled={least() ? 'true' : undefined} onClick={() => zoomBy(-ZOOM_STEP)}>
                        <Glyph name="minus" />
                    </button>
                    <span class="cover-crop-percent" role="status" data-ui="cover-crop-percent">
                        {Math.round(shown().zoom * 100)}%
                    </span>
                    <button type="button" class="button icon small" data-ui="cover-crop-in" aria-label={t('web.cover_crop.zoom_in')} aria-disabled={most() ? 'true' : undefined} onClick={() => zoomBy(ZOOM_STEP)}>
                        <Glyph name="plus" />
                    </button>
                </div>
                <Show when={wrong()}>
                    <p class="field-error" role="alert" data-ui="cover-crop-error">
                        {t('web.cover_crop.failed')}
                    </p>
                </Show>
                <div class="actions">
                    <button type="button" class="button" data-ui="cover-crop-cancel" onClick={() => close(null)}>
                        {t('web.cancel')}
                    </button>
                    <button type="button" class="button primary" data-ui="cover-crop-apply" aria-disabled={busy() ? 'true' : undefined} onClick={() => void apply()}>
                        {t('web.cover_crop.apply')}
                    </button>
                </div>
            </div>
        </Prompt>
    );
}
