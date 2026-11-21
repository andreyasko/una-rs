/**
 * Moving things in a list (a page's blocks, a menu's items), three equal
 * ways, all through one handle per item:
 *
 * - with a mouse, the handle drags its item (HTML drag and drop) onto
 *   another item (before or after it, by which half the pointer is on) or
 *   into a list's empty end;
 * - with the keyboard, Enter or Space on the handle picks the item up; the
 *   arrow keys then move it (up and down in its list; left and right to
 *   the list beside it, or out of and into the item above, mirrored in
 *   right-to-left text), and Enter, Space or Escape puts it down;
 * - with a finger, a press on the handle picks it up too, and shows the
 *   same moves as buttons.
 *
 * Each move is said in a live region ("Moved to 2 of 5 in Main"), and
 * focus stays on the handle, which the list may have drawn again.
 *
 * The handle is a `span` with the button role, not a `button`: Firefox
 * starts no drag from a `button`, however it is marked draggable.
 */
import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';

export type Direction = 'up' | 'down' | 'prev' | 'next';

let region: HTMLElement | null = null;
/** Says `text` to screen readers, once. */
export function announce(text: string) {
    if (!region || !region.isConnected) {
        region = document.createElement('div');
        region.className = 'visually-hidden';
        region.setAttribute('aria-live', 'assertive');
        region.dataset.ui = 'move-status';
        document.body.append(region);
    }
    // Emptied first, so the same words said twice are heard twice.
    region.textContent = '';
    const r = region;
    setTimeout(() => (r.textContent = text), 30);
}

/** Puts focus back on an item's handle once its list is drawn again. */
export function refocus(key: string) {
    requestAnimationFrame(() => document.querySelector<HTMLElement>(`[data-move="${CSS.escape(key)}"]`)?.focus());
}

/** The drag's item, while one is dragged: a key of the list that started it. */
let dragging: string | null = null;
export const dragged = () => dragging;

/** Whether a drop over `el` lands after it: the pointer is on its lower half. */
export const afterHalf = (e: DragEvent, el: HTMLElement) => {
    const r = el.getBoundingClientRect();
    return e.clientY > r.top + r.height / 2;
};

export function MoveHandle(props: {
    /** The item's key, for focus to come back to. */
    id: string;
    /** "Move …", naming the item. */
    label: string;
    moving: boolean;
    onPick: (moving: boolean) => void;
    onMove: (d: Direction) => void;
    /** Words for the sideways moves; none when the item can't go sideways. */
    prev?: string | null;
    next?: string | null;
}): JSX.Element {
    const key = (e: KeyboardEvent) => {
        // A button's keys: Enter and Space pick the item up and put it down.
        if (e.key === 'Enter' || e.key === ' ') {
            e.preventDefault();
            if (!e.repeat) props.onPick(!props.moving);
            return;
        }
        if (!props.moving) return;
        const rtl = getComputedStyle(e.currentTarget as HTMLElement).direction === 'rtl';
        const moves: Record<string, Direction | undefined> = {
            ArrowUp: 'up',
            ArrowDown: 'down',
            ArrowLeft: props.prev || props.next ? (rtl ? 'next' : 'prev') : undefined,
            ArrowRight: props.prev || props.next ? (rtl ? 'prev' : 'next') : undefined,
        };
        const move = moves[e.key];
        if (move) {
            e.preventDefault();
            props.onMove(move);
        } else if (e.key === 'Escape') {
            e.preventDefault();
            e.stopPropagation();
            props.onPick(false);
        }
    };
    return (
        <span class="move" data-moving={props.moving ? 'true' : undefined}>
            <span
                role="button"
                tabindex="0"
                class="move-handle"
                draggable="true"
                data-move={props.id}
                data-ui="move-handle"
                aria-label={props.label}
                aria-pressed={props.moving ? 'true' : 'false'}
                aria-describedby="move-how"
                onClick={() => props.onPick(!props.moving)}
                onKeyDown={key}
                onDragStart={(e) => {
                    dragging = props.id;
                    e.dataTransfer?.setData('text/plain', props.id);
                    if (e.dataTransfer) e.dataTransfer.effectAllowed = 'move';
                    const item = (e.currentTarget as HTMLElement).closest<HTMLElement>('[data-item]');
                    if (item && e.dataTransfer) e.dataTransfer.setDragImage(item, 16, 16);
                }}
                onDragEnd={() => (dragging = null)}
            >
                <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true" fill="currentColor">
                    <circle cx="9" cy="6" r="1.6" />
                    <circle cx="15" cy="6" r="1.6" />
                    <circle cx="9" cy="12" r="1.6" />
                    <circle cx="15" cy="12" r="1.6" />
                    <circle cx="9" cy="18" r="1.6" />
                    <circle cx="15" cy="18" r="1.6" />
                </svg>
            </span>
            <Show when={props.moving}>
                <span class="move-buttons" data-ui="move-buttons">
                    <button type="button" class="button small" data-ui="move-up" onClick={() => props.onMove('up')}>
                        {t('web.studio.move.up')}
                    </button>
                    <button type="button" class="button small" data-ui="move-down" onClick={() => props.onMove('down')}>
                        {t('web.studio.move.down')}
                    </button>
                    <Show when={props.prev}>
                        <button type="button" class="button small" data-ui="move-prev" onClick={() => props.onMove('prev')}>
                            {props.prev}
                        </button>
                    </Show>
                    <Show when={props.next}>
                        <button type="button" class="button small" data-ui="move-next" onClick={() => props.onMove('next')}>
                            {props.next}
                        </button>
                    </Show>
                    <button type="button" class="button small primary" data-ui="move-done" onClick={() => props.onPick(false)}>
                        {t('web.studio.move.done')}
                    </button>
                </span>
            </Show>
        </span>
    );
}

/** The line every handle points to for how to use it. */
export function MoveHow(): JSX.Element {
    return (
        <p id="move-how" class="visually-hidden">
            {t('web.studio.move.how')}
        </p>
    );
}
