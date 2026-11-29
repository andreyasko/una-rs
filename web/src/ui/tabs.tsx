/**
 * Tabs (the APG tabs pattern, automatic activation). The only file that
 * imports UI SDK's tabs: arrow keys move between tabs (mirrored in
 * right-to-left text for a horizontal list), Home and End go to the ends,
 * and Tab moves from the selected tab into its panel.
 *
 * `data-ui` marks the parts for tests: `tabs`, `tab` with `data-value`,
 * `tab-panel`.
 */
import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Tabs as Root, TabsList, TabsPanel, TabsTab } from '@ui-sdk/solid/tabs';
import './ui.css';

export type Tab = { value: string; label: string; panel: () => JSX.Element };
export type TabItem = { value: string; label: string; count?: number };

export function Tabs(props: {
    /** The list's accessible name. */
    label: string;
    tabs: Tab[];
    value?: string;
    defaultValue?: string;
    onChange?: (value: string) => void;
}): JSX.Element {
    return (
        <Root
            class="ui-tabs"
            data-ui="tabs"
            value={props.value}
            defaultValue={props.defaultValue ?? props.tabs[0]?.value}
            onValueChange={(v: unknown) => props.onChange?.(String(v))}
        >
            <TabsList class="ui-tab-list" aria-label={props.label}>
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

/** Standalone horizontal tab bar (no wrapping, scrolls horizontally when tight) for route-driven sections. */
export function TabBar(props: {
    label: string;
    tabs: TabItem[];
    value: string;
    onChange: (value: string) => void;
}): JSX.Element {
    return (
        <Root
            class="ui-tabs"
            data-ui="tabs"
            value={props.value}
            onValueChange={(v: unknown) => {
                if (v !== null && v !== undefined) props.onChange(String(v));
            }}
        >
            <TabsList class="ui-tab-list ui-tab-bar" aria-label={props.label}>
                <For each={props.tabs}>
                    {(tab) => (
                        <TabsTab class="ui-tab" data-ui="tab" data-value={tab.value} value={tab.value}>
                            <span>{tab.label}</span>
                            <Show when={tab.count !== undefined}>
                                <span class="ui-tab-count">{tab.count}</span>
                            </Show>
                        </TabsTab>
                    )}
                </For>
            </TabsList>
        </Root>
    );
}
