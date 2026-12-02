/**
 * The cross-project reference (`/ui/reference` and a table in each section): what UNA (PHP, Artificer),
 * NEO and una-rs use for each design segment, measured in their sources and live pages, and the common
 * default una-rs adopts. Data in `reference.ts`; this draws it. A colour in a cell (#hex, rgb(), rgba())
 * gets a swatch beside it; "light / dark" pairs are written as such.
 */
import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Change, Segment } from './reference';

const COLOR = /(#[0-9a-fA-F]{3,8}\b|rgba?\([^)]*\))/g;

/** A cell's words with a swatch before each colour in them. */
function Valued(props: { text: string }): JSX.Element {
    const parts = () => props.text.split(COLOR);
    return (
        <For each={parts()}>
            {(part, i) =>
                i() % 2 === 1 ? (
                    <span class="ui-ref-color">
                        <span class="ui-ref-swatch" aria-hidden="true" style={{ background: part }} />
                        <code>{part}</code>
                    </span>
                ) : (
                    <>{part}</>
                )
            }
        </For>
    );
}

const CHANGE_WORDS: Record<Change, string> = {
    none: 'No change',
    una: 'UNA changes',
    neo: 'NEO changes',
    both: 'Both change',
    open: 'Owner decides',
};

export function ChangeChip(props: { change: Change }): JSX.Element {
    return <span class={`chip ui-ref-change ${props.change}`}>{CHANGE_WORDS[props.change]}</span>;
}

/** One segment as a table: item, UNA, NEO, una-rs before, the default, and who changes to reach it. */
export function ReferenceTable(props: { segment: Segment }): JSX.Element {
    return (
        <div class="ui-ref-scroll">
            <table class="ui-matrix ui-ref-table">
                <caption class="visually-hidden">{props.segment.title}: UNA, NEO and una-rs values and the common default</caption>
                <thead>
                    <tr>
                        <th scope="col">Item</th>
                        <th scope="col">UNA</th>
                        <th scope="col">NEO</th>
                        <th scope="col">una-rs before</th>
                        <th scope="col">Default (una-rs now)</th>
                        <th scope="col">UNA / NEO</th>
                    </tr>
                </thead>
                <tbody>
                    <For each={props.segment.rows}>
                        {(row) => (
                            <tr>
                                <th scope="row">
                                    {row.item}
                                    <Show when={row.note}>{(n) => <small class="ui-ref-note">{n()}</small>}</Show>
                                </th>
                                <td><Valued text={row.una} /></td>
                                <td><Valued text={row.neo} /></td>
                                <td><Valued text={row.before} /></td>
                                <td class="ui-ref-default"><Valued text={row.default} /></td>
                                <td><ChangeChip change={row.change} /></td>
                            </tr>
                        )}
                    </For>
                </tbody>
            </table>
        </div>
    );
}
