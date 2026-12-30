/** The `event` block, the twin of crates/una-web/templates/blocks/event.html: one event with its time, place and description. */
import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { t } from '../app/i18n';
import { Byline, Frame, Image, type BlockProps } from './parts';
import { dayIn, moment } from './when';

function When(props: { at: string; zone: string; allDay: boolean }): JSX.Element {
    return <time datetime={props.at}>{(props.allDay ? dayIn : moment)(props.at, props.zone)}</time>;
}

export function Event(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Schemas['Event'];
    return (
        <Frame block={props.block} renderer="event">
            <article class="item event" data-id={d().id}>
                <Show when={!props.block.headed}>
                    <h1>{d().title}</h1>
                </Show>
                <Byline p={d().author} at={d().published_at ?? d().created_at} />
                <dl class="info">
                    <dt>{t('web.event.starts')}</dt>
                    <dd>
                        <When at={d().starts_at} zone={d().timezone} allDay={d().all_day} />
                    </dd>
                    <Show when={d().ends_at}>
                        {(ends) => (
                            <>
                                <dt>{t('web.event.ends')}</dt>
                                <dd>
                                    <When at={ends()} zone={d().timezone} allDay={d().all_day} />
                                </dd>
                            </>
                        )}
                    </Show>
                    <Show when={d().location}>
                        <dt>{t('web.event.where')}</dt>
                        <dd>{d().location}</dd>
                    </Show>
                    <Show when={d().going_count > 0}>
                        <dt>{t('web.event.going')}</dt>
                        <dd>{d().going_count}</dd>
                    </Show>
                </dl>
                <Show when={!props.block.headed && d().cover}>
                    <figure class="cover">
                        <Image m={d().cover} alt={d().title} />
                    </figure>
                </Show>
                <Show when={d().body_html}>
                    <div class="body prose" innerHTML={d().body_html ?? ''} />
                </Show>
            </article>
        </Frame>
    );
}
