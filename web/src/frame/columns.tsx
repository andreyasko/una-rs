/**
 * The edges between a page's columns, for the pages that have them (member/page.tsx, pages/resolved.tsx): asked for once
 * the page is drawn and the browser idle, and only where one can be held (column-edge.tsx), a wide window and a mouse.
 */
import { onCleanup } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { pressed } from '../app/chunks';
import { t } from '../app/i18n';
import { remember } from '../app/storage';

const code = pressed(() => import('./column-edge'));
const held = matchMedia('(min-width: 961px) and (pointer: fine)');
const get = () => held.matches && (self.requestIdleCallback ?? setTimeout)(() => void code.get().catch(() => {}));

export function ColumnEdges(props: { layout: string }): JSX.Element {
    get();
    held.addEventListener('change', get);
    onCleanup(() => held.removeEventListener('change', get));
    return <>{props.layout !== 'single' && code.mod()?.Edges({ t, remember, get layout() { return props.layout; } })}</>;
}
