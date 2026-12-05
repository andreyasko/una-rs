/**
 * Tabs (the APG tabs pattern, automatic activation). The only file that
 * imports UI SDK's tabs: arrow keys move between tabs (mirrored in
 * right-to-left text for a horizontal list), Home and End go to the ends,
 * and Tab moves from the selected tab into its panel.
 *
 * `data-ui` marks the parts for tests: `tabs`, `tab` with `data-value`,
 * `tab-panel`.
 */
import { createEffect, createSignal, For, onCleanup } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Tabs as Root, TabsList, TabsPanel, TabsTab } from '@ui-sdk/solid/tabs';
import { attachIndicator, type IndicatorHandle } from '../app/indicator';
import './ui.css';

export type Tab = { value: string; label: string; panel: () => JSX.Element };

export function Tabs(props: {
    /** The list's accessible name. */
    label: string;
    tabs: Tab[];
    value?: string;
    defaultValue?: string;
    onChange?: (value: string) => void;
}): JSX.Element {
    const initial = props.value ?? props.defaultValue ?? props.tabs[0]?.value ?? '';
    const [active, setActive] = createSignal(initial);
    const [dir, setDir] = createSignal<'forward' | 'back' | undefined>(undefined);
    let indicator: IndicatorHandle | undefined;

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
        indicator = attachIndicator(el, 'line');
    };

    return (
        <Root
            class="ui-tabs"
            data-ui="tabs"
            data-dir={dir()}
            value={props.value}
            defaultValue={props.defaultValue ?? props.tabs[0]?.value}
            onValueChange={(v: unknown) => {
                const next = String(v);
                switchTo(next);
                props.onChange?.(next);
            }}
        >
            <TabsList class="ui-tab-list" aria-label={props.label} ref={mountList}>
                <For each={props.tabs}>
                    {(tab) => (
                        <TabsTab class="ui-tab" data-ui="tab" data-value={tab.value} value={tab.value}>
                            {tab.label}
                        </TabsTab>
                    )}
                </For>
            </TabsList>
            <For each={props.tabs}>
                {(tab) => (
                    <TabsPanel class="ui-tab-panel" data-ui="tab-panel" value={tab.value}>
                        {tab.panel()}
                    </TabsPanel>
                )}
            </For>
        </Root>
    );
}
