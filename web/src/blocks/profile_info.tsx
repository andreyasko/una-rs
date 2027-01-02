/** The `profile_info` block, the twin of crates/una-web/templates/blocks/profile_info.html: a profile's information, each value in words. */
import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { day, Frame, type BlockProps } from './parts';
import { t } from '../app/i18n';

type Field = Schemas['InfoField'];
type Value = { type: string; value?: unknown; value_html?: string; min?: number; max?: number };

/** A date, or a date and time, as the server's templates write it (`moment` in render.rs); for a member, in their language and time zone. */
function written(at: string, timed: boolean, member?: boolean): string {
    const date = new Date(at);
    if (member && !Number.isNaN(date.getTime())) {
        // A date is a day and no moment: it is the same one in every zone.
        const how: Intl.DateTimeFormatOptions = timed ? { dateStyle: 'long', timeStyle: 'short' } : { dateStyle: 'long', timeZone: 'UTC' };
        return new Intl.DateTimeFormat(document.documentElement.lang || undefined, how).format(date);
    }
    return timed && at.length >= 16 ? `${day(at)} ${at.slice(11, 16)} UTC` : day(at);
}

/** A field's value in words, or nothing for one without any, as the server's `field_value`; rich text is markup, drawn by `Shown`. */
function fieldValue(f: Field, member?: boolean): string {
    const v = f.value as Value;
    switch (v.type) {
        case 'text':
        case 'textarea':
            return String(v.value ?? '');
        case 'date':
        case 'datetime':
            return v.value ? written(String(v.value), v.type === 'datetime', member) : '';
        case 'number':
            return String(v.value);
        case 'boolean':
            return t(v.value ? 'web.profile.info.yes' : 'web.profile.info.no');
        case 'range':
            return `${v.min} – ${v.max}`;
        case 'select':
        case 'radio':
        case 'multi_select':
        case 'checkboxes':
            return (f.choice_keys ?? []).map((key) => t(key)).join(', ');
        default:
            return '';
    }
}

function Shown(props: { field: Field; member?: boolean }): JSX.Element {
    const v = props.field.value as Value;
    switch (v.type) {
        case 'rich_text':
            return <dd class="prose" innerHTML={v.value_html} />;
        case 'date':
        case 'datetime':
            return (
                <dd>
                    <time datetime={String(v.value)}>{fieldValue(props.field, props.member)}</time>
                </dd>
            );
        case 'textarea':
            return <dd class="text">{fieldValue(props.field)}</dd>;
        default:
            return <dd>{fieldValue(props.field)}</dd>;
    }
}

export function ProfileInfo(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Schemas['ProfileInfo'];
    return (
        <Frame block={props.block} renderer="profile_info">
            <dl class="info">
                <For each={d().fields}>
                    {(f) => (
                        <Show when={(f.value as Value).value_html || fieldValue(f)}>
                            <>
                                <dt>{t(f.label_key)}</dt>
                                <Shown field={f} member={props.member} />
                            </>
                        </Show>
                    )}
                </For>
            </dl>
        </Frame>
    );
}
