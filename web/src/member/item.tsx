/**
 * An item's own page for a member (docs/web-member.md, "The item view"):
 * its title, who made it and for whom, an event's time and place, the body,
 * what is attached (pictures open in the viewer; a video elsewhere is a link), a poll as it stands, link
 * previews, the counts, and the action row's place (seams.tsx), which is
 * told what the API said this viewer may do.
 *
 * The same component shows what a feed held of the item while the whole
 * item loads (`shown.whole` false, marked busy), so the page a card leads
 * to is never blank and its parts don't move when the rest arrives.
 */
import { createSignal, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { failed, pressed } from '../app/chunks';
import { catalog, t } from '../app/i18n';
import { problemText } from '../app/problems';
import { activeProfile } from '../app/session';
import { pause } from '../app/boot';
import { notify } from '../app/notify';
import { navigate } from '../app/router';
import { Lead, type HeadTab, type Subject } from '../blocks/subject';
import { READY_MS, swap, tag } from '../app/transition';
import { mediaUrl, safeUrl, type Activity, type Shown } from './model';
import { Body, Counts, Embed, kindName, Links, MediaList, Who } from './parts';
import { editing, ItemActions, ItemEdit, ItemPoll } from './seams';

const viewer = pressed(() => import('./viewer'));

/** At most `max` characters, cut at a word: a feed post's first words name its page. */
export function clip(text: string, max: number): string {
    const chars = Array.from(text.split(/\s+/).filter(Boolean).join(' '));
    if (chars.length <= max) return chars.join('');
    let cut = chars.slice(0, max - 1).join('');
    const space = cut.lastIndexOf(' ');
    if (space > max / 2) cut = cut.slice(0, space);
    return `${cut.trimEnd()}…`;
}

/** What an item is called: its title, else its first words, else its kind. */
export const itemTitle = (shown: Shown): string => shown.title || clip(shown.text, 80) || kindName(shown.kind);

function EventFacts(props: { event: NonNullable<Shown['event']> }): JSX.Element {
    const moment = (at: string) => {
        try {
            return new Intl.DateTimeFormat(catalog()?.locale ?? 'en', {
                dateStyle: 'full',
                ...(props.event.all_day ? {} : { timeStyle: 'short' }),
                timeZone: props.event.timezone,
            }).format(new Date(at));
        } catch {
            return at;
        }
    };
    return (
        <dl class="facts item-facts" data-ui="event-facts">
            <dt>{t('web.event.starts')}</dt>
            <dd>
                <time datetime={props.event.starts_at}>{moment(props.event.starts_at)}</time>
            </dd>
            <Show when={props.event.ends_at}>
                {(ends) => (
                    <>
                        <dt>{t('web.event.ends')}</dt>
                        <dd>
                            <time datetime={ends()}>{moment(ends())}</time>
                        </dd>
                    </>
                )}
            </Show>
            <Show when={props.event.location}>
                <dt>{t('web.event.where')}</dt>
                <dd>{props.event.location}</dd>
            </Show>
            <Show when={safeUrl(props.event.online_url)}>
                {(url) => (
                    <>
                        <dt>{t('form.events.online_url')}</dt>
                        <dd>
                            <a href={url()} target="_blank" rel="noopener noreferrer nofollow">
                                {url()}
                            </a>
                        </dd>
                    </>
                )}
            </Show>
            <Show when={props.event.going > 0}>
                <dt>{t('web.event.going')}</dt>
                <dd>{t('web.event.going_count', { count: props.event.going })}</dd>
            </Show>
            <Show when={props.event.capacity}>
                <dt>{t('form.events.capacity')}</dt>
                <dd>{props.event.capacity}</dd>
            </Show>
        </dl>
    );
}

/**
 * The way to an event's chat, for its organizer and those who answered going or maybe: its conversation, made the first
 * time someone asks (`PUT /events/{id}/conversation`), then the messenger at it. A talk past the site's size says so.
 * The organizer is who made it, as una-rs has it, not who may edit it: staff may and aren't in the talk, and someone
 * suspended may not and still is.
 */
function EventChat(props: { shown: Shown | null; size: 'mini' | 'small' }): JSX.Element {
    const [busy, setBusy] = createSignal(false);
    const own = () => !!props.shown?.author && props.shown.author.id === activeProfile()?.id;
    const open = async () => {
        if (busy() || !props.shown) return;
        setBusy(true);
        try {
            const { send } = await import('../app/send');
            const c = await send<{ id: string }>('PUT', `/events/${encodeURIComponent(props.shown.id)}/conversation`);
            navigate(`/messages/${c.id}`);
        } catch (e) {
            const words = problemText(e);
            if (words) notify({ title: words, kind: 'error' });
        } finally {
            setBusy(false);
        }
    };
    return (
        <Show when={props.shown?.whole && props.shown.event && (props.shown.event.answered || own())}>
            <button type="button" class={`button ${props.size}`} data-ui="event-chat" aria-busy={busy() ? 'true' : undefined} onClick={() => void open()}>
                {t('web.event.chat')}
            </button>
        </Show>
    );
}

/**
 * An event as its page's header has it (blocks/subject.tsx): its day where another has a picture, when, where and how
 * many are going under its name, its chat, and its parts as tabs.
 */
export function eventSubject(id: string, shown: () => Shown | null, tabs: () => HeadTab[]): Subject {
    const event = () => shown()?.event ?? null;
    const written = (at: string, how: Intl.DateTimeFormatOptions) => {
        try {
            return new Intl.DateTimeFormat(catalog()?.locale ?? 'en', { timeZone: event()?.timezone, ...how }).format(new Date(at));
        } catch {
            return at.slice(0, 10);
        }
    };
    const attendees = () => tabs().find((tab) => tab.id === 'attendees')?.href;
    const going = () => `${t('web.event.going')}: ${event()?.going}`;
    return {
        kind: 'event',
        id,
        cover: () => mediaUrl(event()?.cover, 'large'),
        lead: () => (
            <Lead kind="event" name={shown()?.title ?? ''} starts={event() ? { month: written(event()!.starts_at, { month: 'short' }), day: written(event()!.starts_at, { day: 'numeric' }) } : { month: '', day: '' }}>
                <Show when={event()}>
                    {(e) => (
                        <>
                            <time datetime={e().starts_at}>{written(e().starts_at, { dateStyle: 'medium', ...(e().all_day ? {} : { timeStyle: 'short' }) })}</time>
                            <Show when={e().location}>
                                <span>{e().location}</span>
                            </Show>
                            <Show when={e().going > 0}>
                                <Show when={attendees()} fallback={<span>{going()}</span>}>
                                    {(href) => <a href={href()}>{going()}</a>}
                                </Show>
                            </Show>
                        </>
                    )}
                </Show>
            </Lead>
        ),
        actions: (size) => <EventChat shown={shown()} size={size()} />,
        tabs,
        label: () => t('web.event.sections'),
    };
}

/** `headed`: the page's header has its name and its cover (an event's page). */
export function ItemView(props: { shown: Shown; activity?: Activity; headed?: boolean }): JSX.Element {
    const [viewing, setViewing] = createSignal<number | null>(null);
    const media = () => (props.headed ? props.shown.media.filter((m) => m.id !== props.shown.event?.cover?.id) : props.shown.media);
    const pictures = () => media().filter((m) => m.kind === 'image');
    let article: HTMLElement | undefined;
    // The picture grows into the viewer and back into its place (docs/web-transitions.md, "Pictures").
    const thumb = (index: number) => article?.querySelectorAll('.pictures img')[index];
    const large = () => document.querySelector('[data-ui="media-viewer"] .viewer-stage img');
    const open = (index: number) => {
        const m = pictures()[index];
        // The large picture decoded first, for a moment at most, so the viewer's picture isn't an empty box.
        const decoded = m ? new Image() : null;
        if (decoded && m) decoded.src = mediaUrl(m, 'large');
        void Promise.all([viewer.get(), Promise.race([decoded?.decode().catch(() => {}), pause(READY_MS)])]).then(
            () => swap(() => setViewing(index), 'same', { old: () => tag(thumb(index), 'media'), new: () => tag(large(), 'media') }),
            failed,
        );
    };
    const leave = (close: () => void, at: number) => void swap(close, 'same', { old: () => tag(large(), 'media'), new: () => tag(thumb(at), 'media') });
    const edit = editing(() => article);
    return (
        <article
            ref={(el: HTMLElement) => (article = el)}
            class="item item-view card"
            data-ui="item-view"
            data-id={props.shown.id}
            data-kind={props.shown.kind}
            data-whole={props.shown.whole ? '' : undefined}
            aria-busy={props.shown.whole ? undefined : 'true'}
        >
            <Show when={props.shown.kind !== 'feed_post' || props.shown.marks.length}>
                <p class="card-notes">
                    <Show when={props.shown.kind !== 'feed_post'}>
                        <span class="chip" data-ui="kind">
                            {kindName(props.shown.kind)}
                        </span>
                    </Show>
                    {props.shown.marks.map((mark) => (
                        <span class="chip accent">{t(`web.item.${mark}`)}</span>
                    ))}
                </p>
            </Show>
            {/* A feed post has no title: its first words name the page, to a screen reader and in the tab. */}
            <Show when={!props.headed}>
                <h1 class={props.shown.title ? 'item-title' : 'visually-hidden'}>{itemTitle(props.shown)}</h1>
            </Show>
            <Who shown={props.shown} />
            <Show when={props.shown.event}>{(event) => <EventFacts event={event()} />}</Show>
            {/* Beside a list there is no page header to have it (desktop/pane.tsx). */}
            <Show when={!props.headed}>
                <EventChat shown={props.shown} size="small" />
            </Show>
            <Show when={edit.on()} fallback={<Body shown={props.shown} />}>
                <ItemEdit shown={props.shown} done={edit.stop} />
            </Show>
            <MediaList media={media()} alt={props.shown.title} open={open} large />
            <Embed url={props.shown.embed} />
            <ItemPoll shown={props.shown} />
            <Links links={props.shown.links} />
            <Counts shown={props.shown} />
            <ItemActions shown={props.shown} activity={props.activity} where="page" onEdit={edit.start} />
            <Show when={viewing() !== null && viewer.mod()}>
                {(m) => {
                    const Viewer = m().Viewer;
                    return <Viewer media={pictures()} start={viewing() ?? 0} alt={props.shown.title} onClose={() => setViewing(null)} leave={leave} />;
                }}
            </Show>
        </article>
    );
}
