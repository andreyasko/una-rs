/**
 * Toolbar and icon-only toggle wrappers built on `@ui-sdk/solid/toolbar` and
 * `@ui-sdk/solid/toggle`. One tab stop with arrow-key roving focus across all
 * toggles and toggle groups inside a toolbar.
 */
import { For } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Toggle as SdkToggle, ToggleGroup as SdkToggleGroup, ToggleIcon } from '@ui-sdk/solid/toggle';
import { Toolbar as SdkToolbar, ToolbarSeparator } from '@ui-sdk/solid/toolbar';
import './ui.css';

export function ToolBar(props: { label: string; children: JSX.Element }): JSX.Element {
    return (
        <SdkToolbar class="ui-toolbar" data-ui="toolbar" aria-label={props.label}>
            {props.children}
        </SdkToolbar>
    );
}

export function ToolBarSep(): JSX.Element {
    return <ToolbarSeparator class="ui-toolbar-sep" />;
}

export function IconToggle(props: {
    label: string;
    title?: string;
    pressed: boolean;
    onPressedChange: (pressed: boolean, source: string) => void;
    children: JSX.Element;
}): JSX.Element {
    return (
        <SdkToggle
            class="button ghost icon mini"
            aria-label={props.label}
            title={props.title ?? props.label}
            pressed={props.pressed}
            onPressedChange={(p, d) => props.onPressedChange(p, d.source)}
        >
            <ToggleIcon class="ui-toggle-icon">{props.children}</ToggleIcon>
        </SdkToggle>
    );
}

export type IconToggleOption<T extends string> = {
    value: T;
    label: string;
    icon: () => JSX.Element;
};

export function IconToggleGroup<T extends string>(props: {
    label: string;
    value: T;
    options: IconToggleOption<T>[];
    onValueChange: (value: T, source: string) => void;
}): JSX.Element {
    return (
        <SdkToggleGroup<T>
            class="ui-toggle-group"
            data-ui="toggle-group"
            aria-label={props.label}
            multiple={false}
            deselectable={false}
            value={[props.value]}
            onValueChange={(values, d) => {
                const next = values[0];
                if (next) props.onValueChange(next, d.source);
            }}
        >
            <For each={props.options}>
                {(opt) => (
                    <SdkToggle class="button ghost icon mini" value={opt.value} aria-label={opt.label} title={opt.label}>
                        <ToggleIcon class="ui-toggle-icon">{opt.icon()}</ToggleIcon>
                    </SdkToggle>
                )}
            </For>
        </SdkToggleGroup>
    );
}
