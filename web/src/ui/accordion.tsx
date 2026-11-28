/**
 * Collapsible disclosure list wrapping `@ui-sdk/solid/accordion`.
 */
import { For } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Accordion, AccordionHeader, AccordionItem, AccordionPanel, AccordionTrigger } from '@ui-sdk/solid/accordion';
import './ui.css';

export type AccordionEntry = { value: string; title: string; content: JSX.Element };

export function DisclosureList(props: {
    items: AccordionEntry[];
    defaultValue?: string[];
    multiple?: boolean;
}): JSX.Element {
    return (
        <Accordion class="ui-accordion" data-ui="accordion" defaultValue={props.defaultValue} multiple={props.multiple} collapsible>
            <For each={props.items}>
                {(item) => (
                    <AccordionItem class="ui-accordion-item" value={item.value}>
                        <AccordionHeader class="ui-accordion-header">
                            <AccordionTrigger class="ui-accordion-trigger">
                                <span>{item.title}</span>
                                <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                                    <path d="m6 9 6 6 6-6" />
                                </svg>
                            </AccordionTrigger>
                        </AccordionHeader>
                        <AccordionPanel class="ui-accordion-panel">{item.content}</AccordionPanel>
                    </AccordionItem>
                )}
            </For>
        </Accordion>
    );
}
