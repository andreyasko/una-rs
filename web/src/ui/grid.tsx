/**
 * A data grid (the APG grid pattern) over a table: Tab enters it once, at
 * the cell last focused; arrow keys move between cells (mirrored in
 * right-to-left text), Home and End go to a row's ends, Ctrl+Home and
 * Ctrl+End to the grid's. UI SDK has no grid, so this wrapper is plain
 * Solid; pages use it as they use the others, through these props.
 *
 * Each cell's control carries `data-r` and `data-c` (its row among the
 * grid's rows of cells, and its column) and `tabindex`, -1 but for the
 * first cell: `cellProps(r, c)` gives them. Rows that aren't cells (a
 * group's heading) carry none and are skipped.
 *
 * `data-ui="grid"` marks it for tests.
 */
import type { JSX } from '@solidjs/web';
import './ui.css';

export const cellProps = (r: number, c: number) => ({ 'data-r': String(r), 'data-c': String(c), tabindex: r === 0 && c === 0 ? 0 : -1 });

export function Grid(props: {
    /** The grid's accessible name. */
    label: string;
    /** How many columns of cells, for aria-colcount. */
    columns: number;
    children: JSX.Element;
    class?: string;
    ui?: string;
}): JSX.Element {
    let table: HTMLTableElement | undefined;
    const at = (r: number, c: number) => table?.querySelector<HTMLElement>(`[data-r="${r}"][data-c="${c}"]`) ?? null;
    const rows = () => {
        const all = [...(table?.querySelectorAll<HTMLElement>('[data-r]') ?? [])].map((e) => Number(e.dataset.r));
        return all.length ? Math.max(...all) : -1;
    };
    const lastIn = (r: number) => {
        const cs = [...(table?.querySelectorAll<HTMLElement>(`[data-r="${r}"]`) ?? [])].map((e) => Number(e.dataset.c));
        return cs.length ? Math.max(...cs) : 0;
    };
    const focus = (el: HTMLElement | null) => {
        if (!el) return false;
        el.focus();
        return true;
    };
    const onFocusIn = (e: FocusEvent) => {
        const cell = (e.target as HTMLElement).closest<HTMLElement>('[data-r]');
        if (!cell || !table) return;
        for (const other of table.querySelectorAll<HTMLElement>('[data-r][tabindex="0"]')) if (other !== cell) other.tabIndex = -1;
        cell.tabIndex = 0;
    };
    const onKeyDown = (e: KeyboardEvent) => {
        const cell = (e.target as HTMLElement).closest<HTMLElement>('[data-r]');
        if (!cell) return;
        const r = Number(cell.dataset.r);
        const c = Number(cell.dataset.c);
        const rtl = getComputedStyle(cell).direction === 'rtl';
        let moved = false;
        switch (e.key) {
            case 'ArrowRight':
                moved = focus(at(r, rtl ? c - 1 : c + 1));
                break;
            case 'ArrowLeft':
                moved = focus(at(r, rtl ? c + 1 : c - 1));
                break;
            case 'ArrowDown':
                for (let n = r + 1; n <= rows() && !moved; n++) moved = focus(at(n, Math.min(c, lastIn(n))));
                break;
            case 'ArrowUp':
                for (let n = r - 1; n >= 0 && !moved; n--) moved = focus(at(n, Math.min(c, lastIn(n))));
                break;
            case 'Home':
                moved = focus(e.ctrlKey ? at(0, 0) : at(r, 0));
                break;
            case 'End':
                moved = focus(e.ctrlKey ? at(rows(), lastIn(rows())) : at(r, lastIn(r)));
                break;
            default:
                return;
        }
        // At an edge the key does nothing, but it's still the grid's: the page doesn't scroll.
        e.preventDefault();
        void moved;
    };
    return (
        <div class="ui-grid-scroll">
            <table
                ref={(el: HTMLTableElement) => (table = el)}
                role="grid"
                aria-label={props.label}
                aria-colcount={props.columns}
                class={props.class ?? 'ui-grid'}
                data-ui={props.ui ?? 'grid'}
                onKeyDown={onKeyDown}
                onFocusIn={onFocusIn}
            >
                {props.children}
            </table>
        </div>
    );
}
