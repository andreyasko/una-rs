import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';

export type SectionId = 'all' | 'reference' | 'sizing' | 'webmcp' | 'buttons' | 'inputs' | 'tabs' | 'avatars' | 'cards' | 'overlays' | 'effects' | 'frame' | 'tokens' | 'views';

export type SpecimenMeta = {
    id: string;
    section: Exclude<SectionId, 'all'>;
    title: string;
    description: string;
    source: string;
    tags: string[];
    render: () => JSX.Element;
};

export function Specimen(props: {
    id: string;
    title: string;
    description: string;
    source: string;
    tags?: string[];
    foot?: JSX.Element;
    children: JSX.Element;
}): JSX.Element {
    return (
        <article class="ui-specimen" id={`specimen-${props.id}`}>
            <header class="ui-specimen-head">
                <div>
                    <h2>{props.title}</h2>
                    <p class="ui-specimen-desc">{props.description}</p>
                </div>
                <div class="ui-specimen-tags">
                    <span class={props.source.startsWith('@ui-sdk') ? 'chip accent' : 'chip'}>{props.source}</span>
                    <For each={props.tags ?? []}>{(tag) => <span class="chip">{tag}</span>}</For>
                </div>
            </header>
            <div class="ui-specimen-body">{props.children}</div>
            <Show when={props.foot}>
                <footer class="ui-specimen-foot">{props.foot}</footer>
            </Show>
        </article>
    );
}
