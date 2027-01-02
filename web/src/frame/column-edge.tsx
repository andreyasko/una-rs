/**
 * The edges between a page's columns: a drag sets the width of the column beside the main one, which this browser
 * keeps for every page with a column on that side (`una.column.start`, `una.column.end`; index.html reads them before
 * the first paint). The arrow keys move an edge 16 px, Home and End take the column to its narrowest and widest, and a
 * double click or Enter gives it back its own width.
 *
 * app.css draws the columns from `--column-start` and `--column-end`, and holds a width kept on a wide window to a
 * share of this one, so the main column always has the most room; the widths here are read back from what it drew.
 *
 * A screen with columns of its own has the same edges (`Edge`): a child of its grid, for its first or last track
 * (threads/widths.tsx).
 */
import { createSignal, For, onCleanup } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { t as T } from '../app/i18n';
import type { remember as Remember } from '../app/storage';
import { follow, glow, STEP } from './splitter';
import './column-edge.css';

export type Side = 'start' | 'end';
/** What the page hands its edges: importing them here would make this chunk wait for the app's entry. */
type Deps = { t: typeof T; remember: typeof Remember };
/** A column whose width is dragged: its grid draws it from the custom property `name`, and the browser keeps it as `kept`. */
export type Column = { at: Side; name: `--${string}`; kept: string; min: number; max: number; ui: string };

/** From 200 to 480 px, as index.html takes them. */
const COLUMNS: Record<Side, Column> = {
    start: { at: 'start', name: '--column-start', kept: 'una.column.start', min: 200, max: 480, ui: 'column-edge' },
    end: { at: 'end', name: '--column-end', kept: 'una.column.end', min: 200, max: 480, ui: 'column-edge' },
};
const SIDES: Record<string, Side[]> = { sidebar_left: ['start'], sidebar_right: ['end'], three_columns: ['start', 'end'] };

/** A page's edges, by its layout. */
export function Edges(props: Deps & { layout: string }): JSX.Element {
    return <For each={SIDES[props.layout] ?? []}>{(at) => <Edge t={props.t} remember={props.remember} column={COLUMNS[at]} label={props.t(at === 'start' ? 'web.column.width_start' : 'web.column.width_end')} />}</For>;
}

const root = document.documentElement;
const set = (c: Column, px: number | null) => (px === null ? root.style.removeProperty(c.name) : root.style.setProperty(c.name, `${px}px`));

/** The width the page drew the column at. */
function drawn(page: HTMLElement, at: Side): number {
    const tracks = getComputedStyle(page).gridTemplateColumns.split(' ');
    return Math.round(parseFloat(tracks[at === 'start' ? 0 : tracks.length - 1]!));
}

/** The widest this page draws it: asked of the style sheet, which holds it to a share of the page. */
function widest(page: HTMLElement, c: Column): number {
    const was = root.style.getPropertyValue(c.name);
    set(c, c.max);
    const most = drawn(page, c.at);
    if (was) root.style.setProperty(c.name, was);
    else set(c, null);
    return most;
}

export function Edge(props: Deps & { column: Column; label: string }): JSX.Element {
    const { t, remember, column } = props;
    const { at, min } = column;
    // What it says of itself. A drag and a key go by `width` and `most`: a signal's write is read back only later, and
    // one that starts as the edge comes, before the observer's measure, would take the column to be 0 px wide.
    const [now, setNow] = createSignal(0);
    const [max, setMax] = createSignal(column.max);
    let width = 0;
    let most = column.max;
    let edge!: HTMLElement;
    const page = () => edge.parentElement!;
    const measure = () => {
        if (!edge.isConnected || !edge.offsetParent) return;
        setMax((most = widest(page(), column)));
        setNow((width = drawn(page(), at)));
    };
    // The page is as wide as the window and the sidebar leave it: measured where that comes to rest, not on the way.
    let rest = 0;
    const sized = new ResizeObserver(() => {
        clearTimeout(rest);
        rest = window.setTimeout(measure, 120);
    });
    onCleanup(() => (clearTimeout(rest), sized.disconnect()));
    const apply = (px: number, keep: boolean) => {
        width = Math.round(Math.min(most, Math.max(min, px)));
        set(column, width);
        setNow(width);
        if (keep) remember(column.kept, String(width));
    };
    const reset = () => {
        set(column, null);
        remember(column.kept, null);
        setNow((width = drawn(page(), at)));
    };
    /** 1 when moving right widens the column. */
    const right = () => ((at === 'start') === (getComputedStyle(edge).direction !== 'rtl') ? 1 : -1);
    const grip = (down: PointerEvent) => {
        measure();
        const from = width;
        const way = right();
        let last = from;
        follow(edge, down, {
            move: (e) => apply((last = from + way * (e.clientX - down.clientX)), false),
            // A cancelled drag keeps the width it shows; a press alone does nothing.
            end: (dragged) => dragged && apply(last, true),
        });
    };
    const key = (e: KeyboardEvent) => {
        if (e.altKey || e.ctrlKey || e.metaKey) return;
        measure();
        const to =
            e.key === 'ArrowRight' ? width + right() * STEP
            : e.key === 'ArrowLeft' ? width - right() * STEP
            : e.key === 'Home' ? min
            : e.key === 'End' ? most
            : null;
        if (to === null && e.key !== 'Enter') return;
        e.preventDefault();
        if (to === null) reset();
        else apply(to, true);
    };
    return (
        <div
            ref={(el: HTMLElement) => {
                edge = el;
                queueMicrotask(() => edge.parentElement && sized.observe(edge.parentElement));
            }}
            class={`splitter ${column.ui}`}
            role="separator"
            tabindex="0"
            data-ui={column.ui}
            data-at={at}
            aria-orientation="vertical"
            aria-label={props.label}
            aria-valuemin={min}
            aria-valuemax={max()}
            aria-valuenow={now()}
            title={t('web.column.width_hint')}
            onPointerMove={(e) => glow(edge, e)}
            onPointerDown={grip}
            onDblClick={reset}
            onKeyDown={key}
            onDragStart={(e) => e.preventDefault()}
        />
    );
}
