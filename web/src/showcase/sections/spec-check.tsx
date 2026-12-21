/**
 * The control scale (adopted 2026-12-21), checked on the app's own controls as they draw, with UNA's and NEO's numbers
 * beside it. Heights are a +8 ladder anchored at 44, an icon is half its control's height and its corners a quarter:
 * standard mini 28 / 14 / 7, small 36 / 18 / 9, regular 44 / 22 / 11, large 52 / 26 / 13, xlarge 60 / 30 / 15; compact
 * 24 / 12 / 6, 32 / 16 / 8, 40 / 20 / 10, 48 / 24 / 12, 56 / 28 / 14 (height / icon / corner radius). Beside a label an
 * icon is at most 20 (compact 18), 1.25 times the text. A part nested in another (a segmented control's plate) takes
 * the outer corners less the gap between them. A field takes the corners of the button of its height. A section
 * header's title line and icon box are its actions' height, the glyph 8 px inside.
 *
 * Every part below is the app's own control (controls.css), measured as it draws; a cell is ✗ where it isn't the scale.
 */
import { createSignal, For, onSettled } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Segmented } from '../../ui/segmented';
import { Specimen, type SpecimenMeta } from '../specimen';

type Density = 'standard' | 'compact';
type Size = 'mini' | 'small' | 'regular' | 'large' | 'xlarge';
/** Height, icon, and corners: a number, a pill's, or a nested pair (outer / inner). */
type Metric = { h: number; i: number; r: number | 'round' | string };

/** The scale, per density. */
export const SCALE: Record<Density, Record<Size, Metric>> = {
    standard: { mini: { h: 28, i: 14, r: 7 }, small: { h: 36, i: 18, r: 9 }, regular: { h: 44, i: 22, r: 11 }, large: { h: 52, i: 26, r: 13 }, xlarge: { h: 60, i: 30, r: 15 } },
    compact: { mini: { h: 24, i: 12, r: 6 }, small: { h: 32, i: 16, r: 8 }, regular: { h: 40, i: 20, r: 10 }, large: { h: 48, i: 24, r: 12 }, xlarge: { h: 56, i: 28, r: 14 } },
};

/** Beside a label an icon is at most 1.25 times the text (16 px, compact 15). */
const LABEL_ICON_CAP: Record<Density, number> = { standard: 20, compact: 18 };

/** The owner's proposal: an icon by the control's size, the same in both densities, with no cap beside a label. */
export const PROPOSED_ICON: Record<Size, number> = { mini: 16, small: 20, regular: 24, large: 28, xlarge: 32 };

/**
 * UNA's and NEO's numbers for the same parts (height · icon · corners), read from their sources on 2026-12-21:
 * UNA `template/css/tailwind.css` (heights 1286-1303, icons 1700-1712, small corners 1691; compact changes the heights
 * only), NEO `~/Projects/UNA/neo` `settings/theme/buttons.js` 312-348 (compactHeights; icons and corners kept) and
 * `settings/theme/tabs.js`. This repository's neo/ is older: small corners 8 and no compact density. "—" where they
 * have no such part.
 */
export const OTHERS: Record<string, Record<Density, { una: string; neo: string }>> = {
    'btn-mini': { standard: { una: '28 · 16 · 6', neo: '28 · 16 · 6' }, compact: { una: '24 · 16 · 6', neo: '24 · 16 · 6' } },
    'btn-small': { standard: { una: '36 · 20 · 10', neo: '36 · 20 · 10 (neo/ here: 8)' }, compact: { una: '32 · 20 · 10', neo: '32 · 20 · 10' } },
    'btn-regular': { standard: { una: '44 · 24 · 12', neo: '44 · 24 · 12' }, compact: { una: '36 · 24 · 12', neo: '36 · 24 · 12' } },
    'btn-large': { standard: { una: '52 · 24 · 12', neo: '52 · 24 · 12' }, compact: { una: '44 · 24 · 12', neo: '44 · 24 · 12' } },
    'btn-xlarge': { standard: { una: '64 · 28 · 14', neo: '64 · 28 · 16' }, compact: { una: '52 · 28 · 14', neo: '52 · 28 · 16' } },
    'icon-mini': { standard: { una: '28 · 16 · round', neo: '28 · 16 · round' }, compact: { una: '24 · 16 · round', neo: '24 · 16 · round' } },
    'icon-small': { standard: { una: '36 · 20 · round', neo: '36 · 20 · round' }, compact: { una: '32 · 20 · round', neo: '32 · 20 · round' } },
    'icon-regular': { standard: { una: '44 · 24 · round', neo: '44 · 24 · round' }, compact: { una: '36 · 24 · round', neo: '36 · 24 · round' } },
    chip: { standard: { una: '32 · — · 20', neo: '36 · 20 · 10 (a small button)' }, compact: { una: '—', neo: '—' } },
    'cap-md': { standard: { una: '36 · — · round', neo: '36 · — · round' }, compact: { una: '32 · — · round', neo: '32 · — · round' } },
    segmented: { standard: { una: '36 · 16 · 10 / 6', neo: '36 · 16 · 10 / 6' }, compact: { una: '32 · 16 · 9 / 5', neo: '32 · 16 · 9 / 5' } },
    sidebar: { standard: { una: '44 · 24 · 12 (12 around)', neo: '44 · 20 · 12 (in a 32 circle)' }, compact: { una: '44 · 24 · 12 (no compact)', neo: '36 · 20 · 12' } },
};

type Part = {
    id: string;
    label: string;
    /** Which of the scale's sizes it should take, and whether its corners are a pill's by decision rather than the size's. */
    size: Size;
    round?: boolean;
    /** Has a label beside its icon, which caps the icon. */
    labelled?: boolean;
    /** Has no icon (a field). */
    bare?: boolean;
    /** A section header's icon box: the glyph 8 px inside it. */
    header?: boolean;
    /** Nested: a track around a plate 4 px in, whose corners are the track's less that gap, so the two are concentric. */
    nested?: boolean;
    /** Corners not compared (an underline tab's are its hover's). */
    flat?: boolean;
    note?: string;
    draw: () => JSX.Element;
};

const Plus = () => (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
        <path d="M12 5v14M5 12h14" />
    </svg>
);

/** The sidebar's rows' tab attributes (frame/nav.tsx, RAIL_TABS), copied so the lab doesn't split the frame's chunk. */
const RAIL_TABS = { 'data-variant': 'capsule', 'data-orientation': 'vertical', 'data-size': 'lg', 'data-chrome': 'text', 'data-shape': 'rounded' } as const;

const PARTS: Part[] = [
    { id: 'btn-mini', labelled: true, label: 'Button, mini', size: 'mini', draw: () => <button type="button" class="button mini"><Plus />Mini</button> },
    { id: 'btn-small', labelled: true, label: 'Button, small', size: 'small', draw: () => <button type="button" class="button small"><Plus />Small</button> },
    { id: 'btn-regular', labelled: true, label: 'Button, regular', size: 'regular', draw: () => <button type="button" class="button"><Plus />Regular</button> },
    { id: 'btn-large', labelled: true, label: 'Button, large', size: 'large', draw: () => <button type="button" class="button large"><Plus />Large</button> },
    { id: 'btn-xlarge', labelled: true, label: 'Button, xlarge', size: 'xlarge', draw: () => <button type="button" class="button xlarge"><Plus />Xlarge</button> },
    { id: 'field-small', bare: true, label: 'Field, small', size: 'small', draw: () => <input class="ui-input small" aria-label="Small field sample" placeholder="Field" /> },
    { id: 'field', bare: true, label: 'Field', size: 'large', note: 'A field is a large control’s height by default.', draw: () => <input class="ui-input" aria-label="Field sample" placeholder="Field" /> },
    { id: 'icon-mini', label: 'Icon button, mini', size: 'mini', round: true, note: 'Round by decision (/ui/reference, Buttons).', draw: () => <button type="button" class="button icon mini" aria-label="Mini icon button"><Plus /></button> },
    { id: 'icon-small', label: 'Icon button, small', size: 'small', round: true, draw: () => <button type="button" class="button icon small" aria-label="Small icon button"><Plus /></button> },
    { id: 'icon-regular', label: 'Icon button, regular', size: 'regular', round: true, draw: () => <button type="button" class="button icon" aria-label="Regular icon button"><Plus /></button> },
    { id: 'chip', label: 'Filter chip', size: 'small', round: true, labelled: true, note: 'A pill by decision.', draw: () => <button type="button" class="button chip" aria-pressed="false"><Plus />Chip</button> },
    {
        id: 'cap-sm',
        labelled: true,
        label: 'Capsule tab, sm',
        size: 'mini',
        round: true,
        note: 'The compact page header’s tabs.',
        draw: () => (
            <div class="u-tabs" data-variant="capsule" data-size="sm">
                <span class="u-tab"><Plus />Tab</span>
            </div>
        ),
    },
    {
        id: 'cap-md',
        labelled: true,
        label: 'Capsule tab, md',
        size: 'small',
        round: true,
        note: 'Section tabs, the page header’s.',
        draw: () => (
            <div class="u-tabs" data-variant="capsule">
                <span class="u-tab"><Plus />Tab</span>
            </div>
        ),
    },
    {
        id: 'segmented',
        label: 'Segmented (track / plate)',
        size: 'small',
        nested: true,
        note: 'A small control’s track with a plate 4 px in: the plate’s corners are the track’s less 4, so they nest concentrically, and its icon is the mini’s.',
        draw: () => <Segmented label="Segmented sample" defaultValue="a" options={[{ value: 'a', label: 'One', icon: Plus }, { value: 'b', label: 'Two' }]} />,
    },
    {
        id: 'underline-md',
        labelled: true,
        label: 'Underline tab, md',
        size: 'regular',
        flat: true,
        note: 'Settings’ vertical menus; corners not compared.',
        draw: () => (
            <div class="u-tabs" data-variant="underline">
                <span class="u-tab"><Plus />Tab</span>
            </div>
        ),
    },
    {
        id: 'sidebar',
        labelled: true,
        label: 'Sidebar row',
        size: 'regular',
        note: 'A regular control’s height with a label, folded or not, so folding doesn’t resize its icon.',
        draw: () => (
            <div class="u-tabs rail-items" {...RAIL_TABS}>
                <span class="u-tab nav-item">
                    <span class="nav-icon"><Plus /></span>
                    <span class="nav-label">Sidebar</span>
                </span>
            </div>
        ),
    },
    {
        id: 'head',
        label: 'Section header icon',
        size: 'small',
        flat: true,
        header: true,
        note: 'Its box and the title’s line are the actions’ height (small), the glyph 8 px inside; scrolled, both go to mini (28 · 20, compact 24 · 16).',
        draw: () => (
            <div class="page-head">
                <div class="page-head-lead">
                    <span class="page-head-icon" aria-hidden="true"><Plus /></span>
                    <span class="page-head-title">Title</span>
                </div>
            </div>
        ),
    },
];

const fmt = (m: Metric | null, flat = false): string => (m ? `${m.h} · ${m.i || '—'} · ${flat ? '—' : m.r === 'round' ? 'round' : m.r}` : '—');

function read(el: HTMLElement | null): Metric | null {
    if (!el) return null;
    if (el.classList.contains('ui-segmented')) {
        const plate = el.querySelector<HTMLElement>('.ui-segmented-item');
        const svg = plate?.querySelector('svg');
        const corner = (e: Element | null | undefined) => (e ? Math.round(parseFloat(getComputedStyle(e).borderTopLeftRadius) || 0) : 0);
        return { h: Math.round(el.getBoundingClientRect().height), i: svg ? Math.round(svg.getBoundingClientRect().height) : 0, r: `${corner(el)} / ${corner(plate)}` };
    }
    const h = Math.round(el.getBoundingClientRect().height);
    const svg = el.querySelector('svg');
    const i = svg ? Math.round(svg.getBoundingClientRect().height) : 0;
    const r = parseFloat(getComputedStyle(el).borderTopLeftRadius) || 0;
    return { h, i, r: r >= h / 2 ? 'round' : Math.round(r) };
}

function want(part: Part, density: Density, proposed: boolean): Metric {
    const m = SCALE[density][part.size];
    if (part.nested) return { h: m.h, i: proposed ? PROPOSED_ICON.mini : SCALE[density].mini.i, r: `${m.r} / ${(m.r as number) - 4}` };
    if (part.header) return { h: m.h, i: m.h - 8, r: 0 };
    const i = part.bare ? 0 : proposed ? PROPOSED_ICON[part.size] : part.labelled ? Math.min(m.i, LABEL_ICON_CAP[density]) : m.i;
    return { ...m, i, r: part.round ? 'round' : m.r };
}

type Row = { part: Part; spec: Metric; got: Metric | null; next: Metric; nextGot: Metric | null };

function Column(props: { density: Density }): JSX.Element {
    let box: HTMLDivElement | undefined;
    const [rows, setRows] = createSignal<Row[]>([]);
    const probe = (id: string, strip: 'now' | 'proposed') => {
        const host = box?.querySelector<HTMLElement>(`[data-probe="${strip}"] [data-part="${id}"]`);
        return host?.querySelector<HTMLElement>('.page-head-icon, .ui-segmented, .button, .u-tab, .ui-input') ?? null;
    };
    const measure = () =>
        setRows(PARTS.map((p) => ({ part: p, spec: want(p, props.density, false), got: read(probe(p.id, 'now')), next: want(p, props.density, true), nextGot: read(probe(p.id, 'proposed')) })));
    onSettled(() => {
        const frame = requestAnimationFrame(measure);
        const later = window.setTimeout(measure, 600);
        return () => {
            cancelAnimationFrame(frame);
            clearTimeout(later);
        };
    });
    const ok = (spec: Metric, got: Metric | null, part: Part) => got !== null && got.h === spec.h && got.i === spec.i && (part.flat || got.r === spec.r);
    const strip = (which: 'now' | 'proposed') => (
        <div class="ui-spec-probe" data-probe={which} data-sizing={which === 'proposed' ? 'proposed' : undefined}>
            <span class="ui-spec-probe-name">{which === 'proposed' ? 'Proposed: icons 16 · 20 · 24 · 28 · 32 in both densities' : 'Now: icons half the height, at most 20 (18) beside a label'}</span>
            <For each={PARTS}>
                {(p) => (
                    <span class="ui-spec-probe-part" data-part={p.id} title={p.label}>
                        {p.draw()}
                    </span>
                )}
            </For>
        </div>
    );
    return (
        <div class="ui-density-box ui-spec-col" data-density={props.density} data-ui="sizing-spec-check" ref={(el: HTMLDivElement) => (box = el)}>
            <div class="ui-specimen-row">
                <span class={props.density === 'compact' ? 'chip accent' : 'chip'}>{props.density === 'compact' ? 'Compact · pointer: fine' : 'Standard · touch-safe'}</span>
                <button type="button" class="button ghost mini" onClick={measure}>
                    Measure again
                </button>
            </div>
            {strip('now')}
            {strip('proposed')}
            <div class="ui-ref-scroll">
            <table class="ui-ref-table ui-spec-table">
                <caption class="visually-hidden">Height · icon · corner radius, in px</caption>
                <thead>
                    <tr>
                        <th scope="col">Part</th>
                        <th scope="col">Now</th>
                        <th scope="col">Measured</th>
                        <th scope="col">Proposed</th>
                        <th scope="col">Measured</th>
                        <th scope="col">UNA</th>
                        <th scope="col">NEO</th>
                    </tr>
                </thead>
                <tbody>
                    <For each={rows()}>
                        {(r) => (
                            <tr data-part={r.part.id}>
                                <th scope="row">{r.part.label}</th>
                                <td>{fmt(r.spec, r.part.flat)}</td>
                                <td data-ok={String(ok(r.spec, r.got, r.part))}>{fmt(r.got, r.part.flat)}</td>
                                <td>{fmt(r.next, r.part.flat)}</td>
                                <td data-ok={String(ok(r.next, r.nextGot, r.part))}>{fmt(r.nextGot, r.part.flat)}</td>
                                <td>{OTHERS[r.part.id]?.[props.density].una ?? '—'}</td>
                                <td>{OTHERS[r.part.id]?.[props.density].neo ?? '—'}</td>
                            </tr>
                        )}
                    </For>
                </tbody>
            </table>
            </div>
            <ul class="ui-spec-notes">
                <For each={PARTS.filter((p) => p.note)}>
                    {(p) => (
                        <li>
                            <strong>{p.label}:</strong> {p.note}
                        </li>
                    )}
                </For>
            </ul>
        </div>
    );
}

function SpecCheck(): JSX.Element {
    return (
        <Specimen
            id="sizing-spec-check"
            title="Control sizing: the scale, measured, UNA and NEO"
            description="Height · icon · corner radius in px. Heights on a +8 ladder, icons half the height and corners a quarter. Standard mini 28 · 14 · 7, small 36 · 18 · 9, regular 44 · 22 · 11, large 52 · 26 · 13, xlarge 60 · 30 · 15; compact 24 · 12 · 6, 32 · 16 · 8, 40 · 20 · 10, 48 · 24 · 12, 56 · 28 · 14. Beside a label an icon is at most 20 (compact 18); a nested part takes the outer corners less the gap; a field takes the corners of the button of its height. A section header's title line and icon box are its actions' height, the glyph 8 px inside. Proposed: icons stop following the height, mini 16, small 20, regular 24, large 28, xlarge 32 in both densities with no cap, so compact differs only in height, padding and corners (the bar's Proposed sizing shows it on every specimen). Each part is the app's own control, measured as drawn: ✗ marks a cell that isn't its target."
            source="controls.css + tokens.css"
            tags={['sizing', 'buttons', 'tabs', 'sidebar', 'icons', 'radius', 'scale', 'una-php', 'neo']}
        >
            <div class="ui-spec-grid">
                <For each={['standard', 'compact'] as Density[]}>{(d) => <Column density={d} />}</For>
            </div>
        </Specimen>
    );
}

export const SPEC_CHECK_SPECIMEN: SpecimenMeta = {
    id: 'sizing-spec-check',
    section: 'sizing',
    title: 'Control sizing: the scale, measured, UNA and NEO',
    description: 'The scale’s heights, icons and corners measured on the app’s own controls, beside UNA and NEO.',
    source: 'controls.css + tokens.css',
    tags: ['sizing', 'buttons', 'tabs', 'sidebar', 'icons', 'radius', 'scale', 'una-php', 'neo'],
    render: () => <SpecCheck />,
};
