/**
 * Studio Pages Builder — Layout Selector (Columns, Page width, Sticky
 * sidebars, Unmatched side-block fallback, per-screen Padding/Gap masks, and
 * optional Guest layout override) with a live Member vs. Guest wireframe.
 *
 * Every interactive control uses a `@ui-sdk/solid` wrapper from `src/ui/`
 * (`InlineSwitch`, `Segmented`, `RadioCards`, `ChoiceControl`,
 * `ChipToggleGroup`) so WebMCP / `agent.snapshot()` / `agent.act()` can
 * inspect and change every layout setting directly.
 */
import { createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { t } from '../app/i18n';
import { ChoiceControl } from '../ui/form-controls';
import { ChipToggleGroup, RadioCards } from '../ui/radio';
import { Segmented } from '../ui/segmented';
import { InlineSwitch } from '../ui/switch';
import { SCREENS } from './pickers';

type Layout = Schemas['Layout'];
type Screen = Schemas['Screen'];
type PageDesign = Schemas['PageDesign'];
type PageWidth = Schemas['PageWidth'];
type SideFallback = Schemas['SideFallback'];
type GuestLayoutOverride = Schemas['GuestLayoutOverride'];
type SectionLayout = Schemas['SectionLayout'];

export type LayoutSectionInfo = {
    name: string;
    title: string;
    layout: SectionLayout | null;
};

const WIDTH_OPTIONS: PageWidth[] = ['auto', 'narrow', 'standard', 'wide', 'full'];
const FALLBACK_OPTIONS: SideFallback[] = ['above', 'below', 'hide'];
const LAYOUT_CELLS: Record<Layout, string[]> = {
    single: ['main'],
    sidebar_left: ['side', 'main'],
    sidebar_right: ['main', 'side'],
    three_columns: ['left', 'main', 'right'],
};

type EffectiveCfg = {
    layout: Layout;
    width: PageWidth;
    sticky_columns: boolean;
    side_fallback: SideFallback;
    padding_hidden_on: Screen[];
    gap_hidden_on: Screen[];
};

function effectiveWidthPx(layout: Layout, width: PageWidth): string {
    if (width === 'narrow') return '768 px';
    if (width === 'standard') return '1080 px';
    if (width === 'wide') return '1280 px';
    if (width === 'full') return '100%';
    if (layout === 'single') return '768 px';
    if (layout === 'three_columns') return '1280 px';
    return '1080 px';
}

function widthData(layout: Layout, width: PageWidth): 'narrow' | 'standard' | 'wide' | 'full' {
    if (width !== 'auto') return width;
    if (layout === 'single') return 'narrow';
    if (layout === 'three_columns') return 'wide';
    return 'standard';
}

function LayoutPicture(props: { layout: Layout }): JSX.Element {
    return (
        <span class="layout-picture-v2" aria-hidden="true">
            <span class="layout-picture-head" />
            <span class="layout-picture-cols">
                <For each={LAYOUT_CELLS[props.layout]}>{(cell) => <span class={`layout-cell ${cell}`} />}</For>
            </span>
        </span>
    );
}

function WireframeStage(props: { cfg: EffectiveCfg; viewport: 'desktop' | 'phone' }): JSX.Element {
    const isPhone = () => props.viewport === 'phone';
    const showSingle = () => isPhone() || props.cfg.layout === 'single';
    const w = () => (isPhone() ? 'phone' : widthData(props.cfg.layout, props.cfg.width));
    const padOff = () =>
        (isPhone() && props.cfg.padding_hidden_on.includes('phone')) ||
        (!isPhone() && props.cfg.padding_hidden_on.includes('desktop'));
    const gapOff = () =>
        (isPhone() && props.cfg.gap_hidden_on.includes('phone')) ||
        (!isPhone() && props.cfg.gap_hidden_on.includes('desktop'));

    return (
        <div class="wire-stage">
            <div
                class="wire-frame"
                data-width={w()}
                data-pad-off={padOff() ? 'true' : undefined}
                data-gap-off={gapOff() ? 'true' : undefined}
            >
                <div class="wire-header" />
                <Show
                    when={!showSingle()}
                    fallback={
                        <div class="wire-stack">
                            <Show when={props.cfg.side_fallback === 'above'}>
                                <div class="wire-block side" />
                            </Show>
                            <div class="wire-block main" />
                            <Show when={props.cfg.side_fallback === 'below'}>
                                <div class="wire-block side" />
                            </Show>
                        </div>
                    }
                >
                    <div class={`wire-cols ${props.cfg.layout}`}>
                        <For each={LAYOUT_CELLS[props.cfg.layout]}>
                            {(cell) => (
                                <div class={`wire-block ${cell === 'main' ? 'main' : 'side'}`} data-sticky={cell !== 'main' && props.cfg.sticky_columns ? 'true' : undefined} />
                            )}
                        </For>
                    </div>
                </Show>
            </div>
        </div>
    );
}

export function LayoutSelector(props: {
    mode?: 'page' | 'section';
    layout: Layout;
    design: PageDesign;
    section?: LayoutSectionInfo | null;
    editable: boolean;
    onLayoutChange: (layout: Layout) => void;
    onDesignChange: (design: PageDesign) => void;
}): JSX.Element {
    const [editingAud, setEditingAud] = createSignal<'default' | 'guest'>('default');
    const [viewport, setViewport] = createSignal<'desktop' | 'phone'>('desktop');

    const sectionLayout = () => (props.mode === 'section' ? null : props.section?.layout ?? null);
    const inheriting = () => !!sectionLayout() && props.design.inherit_section_layout !== false;
    const canEdit = () => props.editable && !inheriting();

    const activeGuest = () => (inheriting() ? sectionLayout()!.guest_layout : props.design.guest_layout);
    const hasGuest = () => !!activeGuest();
    const isGuestTab = () => hasGuest() && editingAud() === 'guest';

    const defaultCfg = (): EffectiveCfg => {
        const sl = inheriting() ? sectionLayout() : null;
        if (sl) {
            return {
                layout: sl.layout ?? props.layout,
                width: sl.width ?? 'auto',
                sticky_columns: sl.sticky_columns ?? true,
                side_fallback: sl.side_fallback ?? 'above',
                padding_hidden_on: sl.padding_hidden_on ?? [],
                gap_hidden_on: sl.gap_hidden_on ?? [],
            };
        }
        return {
            layout: props.layout,
            width: props.design.width ?? 'auto',
            sticky_columns: props.design.sticky_columns ?? true,
            side_fallback: props.design.side_fallback ?? 'above',
            padding_hidden_on: props.design.padding_hidden_on ?? [],
            gap_hidden_on: props.design.gap_hidden_on ?? [],
        };
    };

    const guestCfg = (): EffectiveCfg => {
        const g = activeGuest();
        if (!g) return defaultCfg();
        return {
            layout: g.layout ?? defaultCfg().layout,
            width: g.width ?? 'auto',
            sticky_columns: g.sticky_columns ?? true,
            side_fallback: g.side_fallback ?? 'above',
            padding_hidden_on: g.padding_hidden_on ?? [],
            gap_hidden_on: g.gap_hidden_on ?? [],
        };
    };

    const current = () => (isGuestTab() ? guestCfg() : defaultCfg());

    const toggleInheritSection = (inherit: boolean) => {
        if (!props.editable) return;
        const sl = sectionLayout();
        if (!inherit && sl) {
            // Snapshot the inherited section layout into this page's draft as a starting point.
            const nextLayout = sl.layout ?? props.layout;
            if (nextLayout !== props.layout) props.onLayoutChange(nextLayout);
            props.onDesignChange({
                ...props.design,
                inherit_section_layout: false,
                width: sl.width ?? 'auto',
                sticky_columns: sl.sticky_columns ?? true,
                side_fallback: sl.side_fallback ?? 'above',
                padding_hidden_on: [...(sl.padding_hidden_on ?? [])],
                gap_hidden_on: [...(sl.gap_hidden_on ?? [])],
                guest_layout: sl.guest_layout
                    ? {
                          ...sl.guest_layout,
                          padding_hidden_on: [...(sl.guest_layout.padding_hidden_on ?? [])],
                          gap_hidden_on: [...(sl.guest_layout.gap_hidden_on ?? [])],
                      }
                    : null,
            });
            if (!sl.guest_layout) setEditingAud('default');
        } else {
            props.onDesignChange({ ...props.design, inherit_section_layout: true });
            setEditingAud('default');
        }
    };

    const toggleGuestOverride = (on: boolean) => {
        if (!canEdit()) return;
        if (on) {
            const base = defaultCfg();
            const override: GuestLayoutOverride = {
                layout: base.layout,
                width: base.width,
                sticky_columns: base.sticky_columns,
                side_fallback: base.side_fallback,
                padding_hidden_on: [...base.padding_hidden_on],
                gap_hidden_on: [...base.gap_hidden_on],
            };
            props.onDesignChange({ ...props.design, guest_layout: override });
            setEditingAud('guest');
        } else {
            props.onDesignChange({ ...props.design, guest_layout: null });
            setEditingAud('default');
        }
    };

    const patchActive = (patch: Partial<EffectiveCfg>) => {
        if (!canEdit()) return;
        if (isGuestTab()) {
            const cur = guestCfg();
            const next: GuestLayoutOverride = {
                layout: patch.layout ?? cur.layout,
                width: patch.width ?? cur.width,
                sticky_columns: patch.sticky_columns ?? cur.sticky_columns,
                side_fallback: patch.side_fallback ?? cur.side_fallback,
                padding_hidden_on: patch.padding_hidden_on ?? cur.padding_hidden_on,
                gap_hidden_on: patch.gap_hidden_on ?? cur.gap_hidden_on,
            };
            props.onDesignChange({ ...props.design, guest_layout: next });
        } else {
            if (patch.layout && patch.layout !== props.layout) {
                props.onLayoutChange(patch.layout);
            }
            const nextDesign: PageDesign = { ...props.design };
            if (patch.width !== undefined) nextDesign.width = patch.width;
            if (patch.sticky_columns !== undefined) nextDesign.sticky_columns = patch.sticky_columns;
            if (patch.side_fallback !== undefined) nextDesign.side_fallback = patch.side_fallback;
            if (patch.padding_hidden_on !== undefined) nextDesign.padding_hidden_on = patch.padding_hidden_on;
            if (patch.gap_hidden_on !== undefined) nextDesign.gap_hidden_on = patch.gap_hidden_on;
            if (
                patch.width !== undefined ||
                patch.sticky_columns !== undefined ||
                patch.side_fallback !== undefined ||
                patch.padding_hidden_on !== undefined ||
                patch.gap_hidden_on !== undefined
            ) {
                props.onDesignChange(nextDesign);
            }
        }
    };

    const widthHint = (w: PageWidth) => {
        if (w === 'auto') return t('web.studio.pages.width.auto_hint');
        if (w === 'narrow') return '768 px';
        if (w === 'standard') return '1080 px';
        if (w === 'wide') return '1280 px';
        return '100%';
    };

    return (
        <fieldset class="setting-group stack layout-selector" data-ui="layout-selector" data-inherited={inheriting() ? 'true' : undefined}>
            <div class="layout-selector-top">
                <legend>
                    {props.mode === 'section' ? t('web.studio.pages.section_layout') : t('web.studio.pages.layout')}
                    <Show when={inheriting() && props.section}>
                        {(sec) => (
                            <>
                                {' '}
                                <span class="u-pill accent" data-ui="layout-inherited-badge">
                                    {t('web.studio.pages.layout_inherited_badge', { section: sec().title })}
                                </span>
                            </>
                        )}
                    </Show>
                </legend>
                <div class="layout-override-toggle">
                    <span class="ui-label">{t('web.studio.pages.guest_override')}</span>
                    <InlineSwitch
                        label={t('web.studio.pages.guest_override')}
                        checked={hasGuest()}
                        disabled={!canEdit()}
                        ui="page-guest-override"
                        onChange={toggleGuestOverride}
                    />
                </div>
            </div>

            <Show when={props.mode !== 'section' && props.section}>
                {(sec) => (
                    <Show
                        when={sec().layout}
                        fallback={
                            <div class="layout-inherit-bar" data-ui="layout-section-hint">
                                <span class="muted small">
                                    {t('web.studio.pages.layout_section_unset', { section: sec().title })}
                                </span>
                                <a class="button small" href={`/studio/pages/section/${encodeURIComponent(sec().name)}`} data-ui="layout-set-section">
                                    {t('web.studio.pages.layout_set_section')}
                                </a>
                            </div>
                        }
                    >
                        <div class="layout-inherit-bar" data-ui="layout-inherit-bar">
                            <div class="layout-inherit-copy">
                                <InlineSwitch
                                    label={t('web.studio.pages.layout_inherit_section', { section: sec().title })}
                                    checked={inheriting()}
                                    disabled={!props.editable}
                                    ui="page-inherit-section-layout"
                                    onChange={toggleInheritSection}
                                />
                                <span class="ui-label">
                                    {t('web.studio.pages.layout_inherit_section', { section: sec().title })}
                                </span>
                            </div>
                            <a class="button small" href={`/studio/pages/section/${encodeURIComponent(sec().name)}`} data-ui="layout-edit-section">
                                {t('web.studio.pages.section_edit')}
                            </a>
                        </div>
                    </Show>
                )}
            </Show>

            <Show when={hasGuest()}>
                <div class="layout-audience-bar" data-ui="layout-audience-bar">
                    <Segmented
                        label={t('web.studio.pages.layout_audience')}
                        ui="page-layout-audience"
                        value={editingAud()}
                        options={[
                            { value: 'default', label: t('web.studio.pages.layout_audience.default'), ui: 'aud-default' },
                            { value: 'guest', label: t('web.studio.pages.layout_audience.guest'), ui: 'aud-guest' },
                        ]}
                        onValueChange={(v) => setEditingAud(v as 'default' | 'guest')}
                    />
                    <span class="muted small">
                        {isGuestTab() ? t('web.studio.pages.layout_audience.guest_hint') : t('web.studio.pages.layout_audience.default_hint')}
                    </span>
                </div>
            </Show>

            <div class="ui-field">
                <span class="ui-label">{t('web.studio.pages.columns')}</span>
                <RadioCards<Layout>
                    label={t('web.studio.pages.columns')}
                    ui="page-layout"
                    columns={4}
                    disabled={!canEdit()}
                    value={current().layout}
                    options={(Object.keys(LAYOUT_CELLS) as Layout[]).map((l) => ({
                        value: l,
                        label: t(`web.studio.pages.layout.${l}`),
                        visual: () => <LayoutPicture layout={l} />,
                    }))}
                    onValueChange={(layout) => patchActive({ layout })}
                />
            </div>

            <div class="ui-field">
                <div class="layout-field-head">
                    <span class="ui-label">{t('web.studio.pages.width')}</span>
                    <span class="muted small" data-ui="effective-width">
                        {t('web.studio.pages.width_effective', { width: effectiveWidthPx(current().layout, current().width) })}
                    </span>
                </div>
                <RadioCards<PageWidth>
                    label={t('web.studio.pages.width')}
                    ui="page-width"
                    columns={5}
                    disabled={!canEdit()}
                    value={current().width}
                    options={WIDTH_OPTIONS.map((w) => ({
                        value: w,
                        label: t(`web.studio.pages.width.${w}`),
                        hint: widthHint(w),
                    }))}
                    onValueChange={(width) => patchActive({ width })}
                />
            </div>

            <div class="field-row">
                <div class="layout-switch-card">
                    <div class="layout-switch-copy">
                        <span class="ui-label">{t('web.studio.pages.sticky_columns')}</span>
                        <span class="muted small">{t('web.studio.pages.sticky_columns_help')}</span>
                    </div>
                    <InlineSwitch
                        label={t('web.studio.pages.sticky_columns')}
                        checked={current().sticky_columns}
                        disabled={!canEdit()}
                        ui="page-sticky"
                        onChange={(sticky_columns) => patchActive({ sticky_columns })}
                    />
                </div>
                <ChoiceControl
                    id={`page-side-fallback-${props.mode ?? 'page'}-${editingAud()}`}
                    ui="page-side-fallback"
                    label={t('web.studio.pages.side_fallback')}
                    help={t('web.studio.pages.side_fallback_help')}
                    disabled={!canEdit() || current().layout !== 'single'}
                    required
                    choices={FALLBACK_OPTIONS.map((f) => ({ value: f, label: t(`web.studio.pages.side_fallback.${f}`) }))}
                    value={current().side_fallback}
                    onChange={(v) => patchActive({ side_fallback: v as SideFallback })}
                />
            </div>

            <div class="field-row">
                <div class="ui-field">
                    <span class="ui-label">{t('web.studio.pages.padding_hidden_on')}</span>
                    <ChipToggleGroup<Screen>
                        label={t('web.studio.pages.padding_hidden_on')}
                        ui="page-padding"
                        disabled={!canEdit()}
                        value={current().padding_hidden_on}
                        options={SCREENS.map((s) => ({ value: s, label: t(`web.studio.pages.screen.${s}`) }))}
                        onValueChange={(padding_hidden_on) => patchActive({ padding_hidden_on })}
                    />
                </div>
                <div class="ui-field">
                    <span class="ui-label">{t('web.studio.pages.gap_hidden_on')}</span>
                    <ChipToggleGroup<Screen>
                        label={t('web.studio.pages.gap_hidden_on')}
                        ui="page-gap"
                        disabled={!canEdit()}
                        value={current().gap_hidden_on}
                        options={SCREENS.map((s) => ({ value: s, label: t(`web.studio.pages.screen.${s}`) }))}
                        onValueChange={(gap_hidden_on) => patchActive({ gap_hidden_on })}
                    />
                </div>
            </div>

            <div class="layout-wire-preview" data-ui="layout-wire-preview">
                <div class="layout-field-head">
                    <span class="ui-label">{t('web.studio.pages.layout_preview')}</span>
                    <Segmented
                        label={t('web.studio.pages.layout_preview_vp')}
                        ui="page-layout-preview-vp"
                        value={viewport()}
                        options={[
                            { value: 'desktop', label: t('web.studio.pages.screen.desktop') },
                            { value: 'phone', label: t('web.studio.pages.screen.phone') },
                        ]}
                        onValueChange={(v) => setViewport(v as 'desktop' | 'phone')}
                    />
                </div>
                <div class="layout-wire-grid">
                    <div class="layout-wire-col">
                        <div class="layout-wire-meta">
                            <span>{t('web.studio.pages.layout_audience.default')}</span>
                            <span class="muted small">
                                {t(`web.studio.pages.layout.${defaultCfg().layout}`)} · {effectiveWidthPx(defaultCfg().layout, defaultCfg().width)}
                            </span>
                        </div>
                        <WireframeStage cfg={defaultCfg()} viewport={viewport()} />
                    </div>
                    <div class="layout-wire-col">
                        <div class="layout-wire-meta">
                            <span>
                                {t('web.studio.pages.layout_audience.guest_short')}{' '}
                                <span class={hasGuest() ? 'u-pill accent' : 'u-pill'}>
                                    {hasGuest() ? t('web.studio.pages.guest_custom') : t('web.studio.pages.guest_inherits')}
                                </span>
                            </span>
                            <span class="muted small">
                                {t(`web.studio.pages.layout.${guestCfg().layout}`)} · {effectiveWidthPx(guestCfg().layout, guestCfg().width)}
                            </span>
                        </div>
                        <WireframeStage cfg={guestCfg()} viewport={viewport()} />
                    </div>
                </div>
            </div>
        </fieldset>
    );
}
