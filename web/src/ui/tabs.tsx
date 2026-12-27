/**
 * Tabs (the APG tabs pattern, automatic activation). The only file that
 * imports UI SDK's tabs: arrow keys move between tabs (mirrored in
 * right-to-left text for a horizontal list), Home and End go to the ends,
 * and Tab moves from the selected tab into its panel.
 *
 * `data-ui` marks the parts for tests: `tabs`, `tab` with `data-value`,
 * `tab-panel`.
 *
 * Tabs are for content: each tab has a panel of its own (Settings and
 * Revisions). To pick one value for the same content (a sort, a view, a
 * setting) use `Segmented`, a radio group. Tabs that are pages are links in a
 * `<nav>` with the same classes (`.u-tabs`, controls.css) and no UI SDK
 * (docs/web-controls.md, "Tabs and segmented controls").
 */
import { createEffect, createSignal, For, onCleanup, Show, untrack } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Tabs as Root, TabsList, TabsPanel, TabsTab } from '@ui-sdk/solid/tabs';
import { attachIndicator, type IndicatorHandle } from '../app/indicator';
import './ui.css';

export type Tab = {
    value: string;
    label: string;
    panel: () => JSX.Element;
    /** A decorative icon before the label. */
    icon?: () => JSX.Element;
    /** A number after the label, as a profile's Followers. */
    count?: number;
};

/** `capsule` (the default): pills, the chosen one under a sliding accent fill; `underline`: words over a line. */
export type TabsVariant = 'underline' | 'capsule';

export function Tabs(props: {
    /** The list's accessible name. */
    label: string;
    tabs: Tab[];
    value?: string;
    defaultValue?: string;
    onChange?: (value: string) => void;
    variant?: TabsVariant;
    /** `sm` for tabs inside a card or a panel; `lg` (capsules) for a sidebar's rows. */
    size?: 'md' | 'sm' | 'lg';
    /** Capsules: `text` leaves the tabs not chosen as words alone, with no resting fill. */
    chrome?: 'filled' | 'text';
    /** Capsules: `rounded` gives them a control's corners rather than a pill's. */
    shape?: 'pill' | 'rounded';
    /** `vertical` stacks the tabs (Up and Down move between them) with the line beside them. */
    orientation?: 'horizontal' | 'vertical';
    /** Whether a mark slides to the chosen tab. Capsules crossfade their fill in place unless `true`; underline tabs
     * slide their line unless `false`. */
    slide?: boolean;
}): JSX.Element {
    const initial = props.value ?? props.defaultValue ?? props.tabs[0]?.value ?? '';
    const [active, setActive] = createSignal(initial);
    const [dir, setDir] = createSignal<'forward' | 'back' | undefined>(undefined);
    let indicator: IndicatorHandle | undefined;

    const variant = (): TabsVariant => props.variant ?? 'capsule';
    const vertical = () => props.orientation === 'vertical';
    const indexOf = (v: string) => props.tabs.findIndex((t) => t.value === v);

    const switchTo = (next: string) => {
        const prev = active();
        if (next !== prev) {
            const from = indexOf(prev);
            const to = indexOf(next);
            if (from >= 0 && to >= 0 && from !== to) setDir(to > from ? 'forward' : 'back');
            setActive(next);
            queueMicrotask(() => indicator?.sync(true));
        }
    };

    createEffect(
        () => props.value,
        (val) => {
            if (val !== undefined) switchTo(val);
        },
    );

    onCleanup(() => {
        indicator?.destroy();
        indicator = undefined;
    });

    const mountList = (el: HTMLElement) => {
        indicator?.destroy();
        indicator = attachIndicator(el, variant() === 'capsule' ? (props.slide === true ? 'chip' : 'none') : props.slide === false ? 'none' : vertical() ? 'side-line' : 'line');
    };

    return (
        <Root
            class="ui-tabs"
            data-ui="tabs"
            data-dir={dir()}
            orientation={vertical() ? 'vertical' : 'horizontal'}
            value={props.value}
            defaultValue={props.defaultValue ?? props.tabs[0]?.value}
            onValueChange={(v: unknown) => {
                const next = String(v);
                switchTo(next);
                props.onChange?.(next);
            }}
        >
            <TabsList
                class="u-tabs"
                data-variant={variant()}
                data-size={props.size === 'md' ? undefined : props.size}
                data-chrome={props.chrome === 'text' ? 'text' : undefined}
                data-shape={props.shape === 'rounded' ? 'rounded' : undefined}
                data-orientation={vertical() ? 'vertical' : undefined}
                aria-label={props.label} ref={mountList}>
                {/* By value, here and below: a list made anew, as when `me()` is asked again, keeps each tab and its panel as they
                 * are, with what is open or typed in them. */}
                <For each={props.tabs} keyed={(tab) => tab.value}>
                    {(tab) => (
                        <TabsTab class="u-tab" data-ui="tab" data-value={tab().value} value={tab().value}>
                            {untrack(() => tab().icon)?.()}
                            <span>{tab().label}</span>
                            <Show when={tab().count !== undefined}>
                                <span class="u-tab-count">
                                    <span class="visually-hidden"> (</span>
                                    {tab().count}
                                    <span class="visually-hidden">)</span>
                                </span>
                            </Show>
                        </TabsTab>
                    )}
                </For>
            </TabsList>
            <For each={props.tabs} keyed={(tab) => tab.value}>
                {(tab) => (
                    <TabsPanel class="ui-tab-panel" data-ui="tab-panel" value={tab().value}>
                        {untrack(() => tab().panel)()}
                    </TabsPanel>
                )}
            </For>
        </Root>
    );
}
