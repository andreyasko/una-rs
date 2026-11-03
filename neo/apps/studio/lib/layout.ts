import type { Schema } from './api';

export type Layout = Schema<'Layout'>;

/** Cells of each layout, in display order (una-layout's `Layout::cells`). */
export const CELLS: Record<Layout, string[]> = {
    single: ['main'],
    sidebar_right: ['main', 'side'],
    sidebar_left: ['side', 'main'],
    three_columns: ['left', 'main', 'right'],
};

export const LAYOUT_NAMES: Record<Layout, string> = {
    single: 'One column',
    sidebar_right: 'Sidebar on the right',
    sidebar_left: 'Sidebar on the left',
    three_columns: 'Three columns',
};
