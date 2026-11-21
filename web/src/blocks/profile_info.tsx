/** The `profile_info` block, the twin of crates/una-web/templates/blocks/profile_info.html: a profile's information: the values shown as text. */
import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { Frame, type BlockProps } from './parts';
import { t } from '../app/i18n';

/** A field's value in words, or nothing for one shown otherwise (a yes or no, rich text, a range), as the server's `field_value`. */
function fieldValue(f: Schemas['InfoField']): string {
    const v = f.value as { type: string; value?: unknown };
    switch (v.type) {
        case 'text':
        case 'textarea':
        case 'date':
        case 'datetime':
            return String(v.value ?? '');
        case 'number':
            return String(v.value);
        case 'select':
        case 'radio':
        case 'multi_select':
        case 'checkboxes':
            return (f.choice_keys ?? []).map((key) => t(key)).join(', ');
        default:
            return '';
    }
}

export function ProfileInfo(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Schemas['ProfileInfo'];
    return (
        <Frame block={props.block} renderer="profile_info">
            <dl class="info">
                <For each={d().fields}>
                    {(f) => (
                        <Show when={fieldValue(f)}>
                            <>
                                <dt>{t(f.label_key)}</dt>
                                <dd>{fieldValue(f)}</dd>
                            </>
                        </Show>
                    )}
                </For>
            </dl>
        </Frame>
    );
}
