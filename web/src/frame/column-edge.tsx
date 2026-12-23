/**
 * The edges between a page's columns: a drag sets the width of the column beside the main one, which this browser
 * keeps for every page with a column on that side (`una.column.start`, `una.column.end`; index.html reads them before
 * the first paint). The arrow keys move an edge 16 px, Home and End take the column to its narrowest and widest, and a
 * double click or Enter gives it back its own width.
 *
 * app.css draws the columns from `--column-start` and `--column-end`, and holds a width kept on a wide window to a
 * share of this one, so the main column always has the most room; the widths here are read back from what it drew.
 */
import { createSignal, For, onCleanup } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { t as T } from '../app/i18n';
import type { remember as Remember } from '../app/storage';
import { follow, glow, STEP } from './splitter';
import './column-edge.css';

/** As index.html takes them. */
const MIN = 200;
const MAX = 480;

export type Side = 'start' | 'end';
/** What the page hands its edges: importing them here would make this chunk wait for the app's entry. */
type Deps = { t: typeof T; remember: typeof Remember };

const SIDES: Record<string, Side[]> = { sidebar_left: ['start'], sidebar_right: ['end'], three_columns: ['start', 'end'] };

/** A page's edges, by its layout. */
export function Edges(props: Deps & { layout: string }): JSX.Element {
    return <For each={SIDES[props.layout] ?? []}>{(at) => <Edge t={props.t} remember={props.remember} at={at} />}</For>;
}

const root = document.documentElement;
const set = (at: Side, px: number | null) => (px === null ? root.style.removeProperty(`--column-${at}`) : root.style.setProperty(`--column-${at}`, `${px}px`));

/** The width the page drew the column at. */
function drawn(page: HTMLElement, at: Side): number {
    const tracks = getComputedStyle(page).gridTemplateColumns.split(' ');
    return Math.round(parseFloat(tracks[at === 'start' ? 0 : tracks.length - 1]!));
}

/** The widest this page draws it: asked of the style sheet, which holds it to a share of the page. */
function widest(page: HTMLElement, at: Side): number {
    const was = root.style.getPropertyValue(`--column-${at}`);
    set(at, MAX);
    const most = drawn(page, at);
    if (was) root.style.setProperty(`--column-${at}`, was);
    else set(at, null);
    return most;
}

function Edge(props: Deps & { at: Side }): JSX.Element {
    const { t, remember, at } = props;
    // What it says of itself. A drag and a key go by `width` and `most`: a signal's write is read back only later, and
    // one that starts as the edge comes, before the observer's measure, would take the column to be 0 px wide.
    const [now, setNow] = createSignal(0);
    const [max, setMax] = createSignal(MAX);
    let width = 0;
    let most = MAX;
    let edge!: HTMLElement;
    const page = () => edge.parentElement!;
    const measure = () => {
        if (!edge.isConnected || !edge.offsetParent) return;
        setMax((most = widest(page(), at)));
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
        width = Math.round(Math.min(most, Math.max(MIN, px)));
        set(at, width);
        setNow(width);
        if (keep) remember(`una.column.${at}`, String(width));
    };
    const reset = () => {
        set(at, null);
        remember(`una.column.${at}`, null);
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
            : e.key === 'Home' ? MIN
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
            class="splitter column-edge"
            role="separator"
            tabindex="0"
            data-ui="column-edge"
            data-at={at}
            aria-orientation="vertical"
            aria-label={t(at === 'start' ? 'web.column.width_start' : 'web.column.width_end')}
            aria-valuemin={MIN}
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
