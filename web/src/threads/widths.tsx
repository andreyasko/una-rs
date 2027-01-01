/**
 * The widths of the columns (docs/web-member-threads.md, "The columns"), which the viewer drags as a page's
 * (frame/column-edge.tsx): the list of every group's threads, a group's channels, and the thread beside an open channel.
 * This browser keeps each. threads.css draws the columns from them, and holds one kept on a wide window to a share of
 * this one.
 */
import { For } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { recall, remember } from '../app/storage';
import { Edge, type Column } from '../frame/column-edge';

const LIST = { at: 'start', name: '--threads-list', kept: 'una.threads.list', min: 240, max: 480, ui: 'threads-edge' } as const satisfies Column;
const CHANNELS = { at: 'start', name: '--threads-channels', kept: 'una.threads.channels', min: 180, max: 360, ui: 'threads-edge' } as const satisfies Column;
const THREAD = { at: 'end', name: '--threads-thread', kept: 'una.threads.thread', min: 320, max: 720, ui: 'threads-edge' } as const satisfies Column;

// Before the first of the screens is drawn, so none moves.
for (const column of [LIST, CHANNELS, THREAD]) {
    const px = Number(recall(column.kept));
    if (px >= column.min && px <= column.max) document.documentElement.style.setProperty(column.name, `${px}px`);
}

/** The edge beside the list of every group's threads. */
export const ListEdge = (): JSX.Element => <Edge t={t} remember={remember} column={LIST} label={t('web.threads.width.list')} />;

/** The edges beside a group's channels and its open thread. */
export const GroupEdges = (): JSX.Element => (
    <For each={[{ column: CHANNELS, label: t('web.threads.width.channels') }, { column: THREAD, label: t('web.threads.width.thread') }]}>{(e) => <Edge t={t} remember={remember} column={e.column} label={e.label} />}</For>
);
