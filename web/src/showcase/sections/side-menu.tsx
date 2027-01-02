/**
 * The sidebar's Create row and the menu it opens beside it, as the app draws them: `frame/create.tsx` itself, with
 * what the signed-in viewer can make (`GET /layout/navigation`'s `add`), standard and compact side by side. Each
 * column measures the row and its open menu against the tokens they should take (docs/web-controls.md, "Sizes come
 * from tokens"). The agent panel is the same menu through WebMCP.
 */
import { createSignal, For, onSettled, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../../app/i18n';
import { navigation } from '../../app/navigation';
import { Create } from '../../frame/create';
import { createAgent } from '../../ui/agent';
import { BESIDE } from '../../ui/beside';
import { Specimen, type SpecimenMeta } from '../specimen';

type Density = 'standard' | 'compact';
/** The sidebar's rows' tab attributes (frame/nav.tsx, RAIL_TABS), copied so the showcase doesn't split the frame's chunk. */
const RAIL_TABS = { 'data-variant': 'capsule', 'data-orientation': 'vertical', 'data-size': 'lg', 'data-chrome': 'text', 'data-shape': 'rounded' } as const;

/** What is measured, the token it takes (or the pixels it is), and how to read it with the menu open. */
type Part = { part: string; token: string; read: (row: HTMLElement, menu: HTMLElement) => number | undefined };
const wide = (el: Element | null) => el?.getBoundingClientRect().width;
const tall = (el: Element | null) => el?.getBoundingClientRect().height;
const PARTS: Part[] = [
    { part: 'Row height', token: '--control-md', read: (row) => tall(row) },
    { part: 'Row icon', token: '--icon-md', read: (row) => wide(row.querySelector('.nav-icon > svg')) },
    { part: 'Row chevron', token: '--icon-xs', read: (row) => Number.parseFloat(getComputedStyle(row.querySelector('.nav-label')!, '::after').inlineSize) },
    { part: 'Menu row height', token: '--row-menu-height', read: (_, menu) => tall(menu.querySelector('.ui-menu-item')) },
    { part: 'Menu icon', token: '--icon-md', read: (_, menu) => wide(menu.querySelector('.u-menu-row-icon > svg')) },
    // Whole pixels: a column can start on half of one, and a popup is placed on the next.
    { part: 'Beside the row', token: `${BESIDE}px`, read: (row, menu) => Math.floor(menu.getBoundingClientRect().left - row.getBoundingClientRect().right) },
];

type Row = { part: string; token: string; want: string; got: string | null };
const name = (d: Density) => `Create, ${d}`;

function Column(props: { density: Density }): JSX.Element {
    let box: HTMLDivElement | undefined;
    const [rows, setRows] = createSignal<Row[]>([]);
    const measure = () => {
        const row = box?.querySelector<HTMLElement>('.rail-create');
        const menu = box?.querySelector<HTMLElement>('.ui-menu-create:popover-open');
        const of = (token: string) => (token.startsWith('--') ? (box ? getComputedStyle(box).getPropertyValue(token).trim() : '') : token);
        setRows(
            PARTS.map((p) => {
                const got = row && menu ? p.read(row, menu) : undefined;
                return { part: p.part, token: p.token, want: of(p.token), got: got === undefined ? null : `${Math.round(got * 10) / 10}px` };
            }),
        );
    };
    onSettled(() => {
        measure();
        // Once it has come out of its row's side: measured on the way, it is a little smaller.
        const onToggle = () => setTimeout(measure, 400);
        box?.addEventListener('toggle', onToggle, true);
        return () => box?.removeEventListener('toggle', onToggle, true);
    });
    return (
        <div class="ui-density-box ui-account-specimen" data-density={props.density} data-ui="side-menu-specimen" ref={(el: HTMLDivElement) => (box = el)}>
            <div class="ui-specimen-row">
                <span class={props.density === 'compact' ? 'chip accent' : 'chip'}>{props.density === 'compact' ? 'Compact · pointer: fine' : 'Standard · touch-safe'}</span>
            </div>
            <Show when={navigation()?.add?.items.length} fallback={<p class="ui-compare-note">Sign in to see what you can create here.</p>}>
                <div class="u-tabs ui-side-row" {...RAIL_TABS}>
                    <Create t={(key, args) => (key === 'web.nav.create' ? name(props.density) : t(key, args))} folded={() => false} />
                </div>
            </Show>
            <table class="ui-ref-table ui-account-measure" data-ui="side-menu-measure">
                <thead>
                    <tr>
                        <th scope="col">Part</th>
                        <th scope="col">Token</th>
                        <th scope="col">Takes</th>
                        <th scope="col">Measured</th>
                    </tr>
                </thead>
                <tbody>
                    <For each={rows()}>
                        {(r) => (
                            <tr data-ok={r.got === null ? undefined : String(r.got === r.want)}>
                                <th scope="row">{r.part}</th>
                                <td>
                                    <code>{r.token}</code>
                                </td>
                                <td>{r.want}</td>
                                <td>{r.got === null ? '—' : r.got === r.want ? `${r.got} ✓` : `${r.got} ✗`}</td>
                            </tr>
                        )}
                    </For>
                </tbody>
            </table>
        </div>
    );
}

function SideMenuSpecimen(): JSX.Element {
    const [output, setOutput] = createSignal('');
    const agent = createAgent();
    const ours = () => agent.snapshot().filter((c) => (c.label ?? '').startsWith('Create, '));
    return (
        <Specimen
            id="overlays-side-menu"
            title="Beside the sidebar: the app’s own Create row and menu"
            description="frame/create.tsx itself, a sidebar row whose chevron says its menu opens beside it (side=&quot;end&quot;, on a menu or a popover: the notifications open the same way). Each column measures the row and the open menu against their tokens; nothing here is styled for the showcase."
            source="@ui-sdk/solid/menu"
            tags={['menu', 'sidebar', 'create', 'density', 'tokens', 'webmcp']}
        >
            <div class="ui-account-grid">
                <For each={['standard', 'compact'] as Density[]}>{(d) => <Column density={d} />}</For>
            </div>
            <div class="ui-specimen-row">
                <button type="button" class="button small" data-ui="side-agent-snapshot" onClick={() => setOutput(JSON.stringify(ours(), null, 2))}>
                    agent.snapshot()
                </button>
            </div>
            <Show when={output()}>
                <pre class="ui-mcp-pre" data-ui="side-agent-output">
                    {output()}
                </pre>
            </Show>
        </Specimen>
    );
}

export const SIDE_MENU_SPECIMEN: SpecimenMeta = {
    id: 'overlays-side-menu',
    section: 'overlays',
    title: 'Beside the sidebar: the app’s own Create row and menu',
    description: 'The real Create row and the menu it opens beside the sidebar, with live measurements against their tokens.',
    source: '@ui-sdk/solid/menu',
    tags: ['menu', 'sidebar', 'create', 'density', 'tokens', 'webmcp'],
    render: () => <SideMenuSpecimen />,
};
