/**
 * Small chevron pagination control (`36×36px` icon-only `.button-group` with
 * `16px` Lucide chevrons and muted `14px tabular-nums` range text spaced `12px` beside it).
 */
import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Glyph } from './glyphs';
import './controls.css';

export function Pagination(props: {
    label: string;
    previousLabel: string;
    nextLabel: string;
    hasPrevious: boolean;
    hasNext: boolean;
    range?: string;
    onPrevious: () => void;
    onNext: () => void;
}): JSX.Element {
    return (
        <nav class="ui-pagination" aria-label={props.label} data-ui="pagination">
            <div class="button-group small ui-pagination-btns" role="group" aria-label={props.label}>
                <button
                    type="button"
                    class="button icon small ui-pagination-btn"
                    data-ui="pagination-prev"
                    aria-label={props.previousLabel}
                    title={props.previousLabel}
                    disabled={!props.hasPrevious}
                    onClick={() => props.hasPrevious && props.onPrevious()}
                >
                    <Glyph name="chevron-left" size={16} />
                </button>
                <button
                    type="button"
                    class="button icon small ui-pagination-btn"
                    data-ui="pagination-next"
                    aria-label={props.nextLabel}
                    title={props.nextLabel}
                    disabled={!props.hasNext}
                    onClick={() => props.hasNext && props.onNext()}
                >
                    <Glyph name="chevron-right" size={16} />
                </button>
            </div>
            <Show when={props.range}>
                {(text) => (
                    <span class="ui-pagination-info" data-ui="pagination-info">
                        {text()}
                    </span>
                )}
            </Show>
        </nav>
    );
}
