/**
 * What an item's card in a feed and its own page share: who and when, the
 * audience, the body, media, link previews and the counts. Read-only; the
 * controls, a poll's among them, are 4c's (seams.tsx).
 *
 * The only markup taken from the API is a field named `*_html`
 * (`body_html`), which una-rs sanitized when it was saved. Everything else
 * is text. A link's address is followed only when it is http or https.
 */
import { createMemo, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { catalog, has, t } from '../app/i18n';
import { formatDuration, profileHref } from '../blocks/parts';
import { ago, fileSize, hasPreview, mediaUrl, safeUrl, type LinkPreview, type Media, type Profile, type Shown } from './model';

const locale = () => catalog()?.locale ?? 'en';

/** A moment: how long ago for the last week, the date before that; the whole date and time on hover and to a screen reader's `datetime`. */
export function When(props: { at: string | null | undefined; href?: string | null }): JSX.Element {
    const words = () => {
        const at = props.at;
        if (!at) return '';
        const recent = ago(at, Date.now());
        try {
            if (recent) return recent[1] === 'second' ? t('web.when.now') : new Intl.RelativeTimeFormat(locale(), { numeric: 'auto', style: 'short' }).format(recent[0], recent[1]);
            return new Intl.DateTimeFormat(locale(), { dateStyle: 'medium' }).format(new Date(at));
        } catch {
            return at.slice(0, 10);
        }
    };
    const whole = () => {
        try {
            return props.at ? new Intl.DateTimeFormat(locale(), { dateStyle: 'full', timeStyle: 'short' }).format(new Date(props.at)) : '';
        } catch {
            return props.at ?? '';
        }
    };
    const time = () => (
        <time datetime={props.at ?? ''} title={whole()}>
            {words()}
        </time>
    );
    return (
        <Show when={props.at}>
            <Show when={props.href} fallback={time()}>
                <a class="when" href={props.href ?? ''}>
                    {time()}
                </a>
            </Show>
        </Show>
    );
}

/** A profile's picture, or its first letter, with Option 1 online indicator when present. */
export function Face(props: { p: Profile | null }): JSX.Element {
    const online = () => Boolean((props.p as { online?: boolean } | null)?.online);
    return (
        <span class="avatar-wrap" aria-hidden="true">
            <span class="face">
                <Show when={props.p?.avatar} fallback={(props.p?.display_name.trim()[0] ?? '?').toUpperCase()}>
                    <img src={`${props.p?.avatar}?size=thumb`} alt="" width="40" height="40" loading="lazy" />
                </Show>
            </span>
            <Show when={online()}>
                <span class="online-dot" />
            </Show>
        </span>
    );
}

/** The words for an audience, when it isn't everyone. */
export function Audience(props: { audience: string }): JSX.Element {
    const key = () => `form.audience.${props.audience}`;
    return (
        <Show when={props.audience !== 'public'}>
            <span class="chip audience" data-audience={props.audience}>
                <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                    {props.audience === 'private' ? (
                        <>
                            <rect width="18" height="11" x="3" y="11" rx="2" />
                            <path d="M7 11V7a5 5 0 0 1 10 0v4" />
                        </>
                    ) : (
                        <>
                            <path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2" />
                            <circle cx="9" cy="7" r="4" />
                            <path d="M22 21v-2a4 4 0 0 0-3-3.87" />
                        </>
                    )}
                </svg>
                {has(key()) ? t(key()) : props.audience}
            </span>
        </Show>
    );
}

/** Who made it and when, with who may see it. `labelId` names the author's element, which labels the card. */
export function Who(props: { shown: Shown; href?: string | null; labelId?: string }): JSX.Element {
    return (
        <div class="who-line" data-vt-row>
            <Face p={props.shown.author} />
            <div class="who-words">
                <Show
                    when={props.shown.author}
                    fallback={
                        <span class="author" id={props.labelId}>
                            {t('web.item.anonymous')}
                        </span>
                    }
                >
                    {(p) => (
                        <a class="author" id={props.labelId} href={profileHref(p())}>
                            {p().display_name}
                        </a>
                    )}
                </Show>
                <span class="meta">
                    <When at={props.shown.at} href={props.href} />
                    <Audience audience={props.shown.audience} />
                </span>
            </div>
        </div>
    );
}

/** An item's text: its sanitized rich text, else its plain text. */
export function Body(props: { shown: Shown; clamp?: boolean }): JSX.Element {
    return (
        <Show
            when={props.shown.body_html}
            fallback={
                <Show when={props.shown.text}>
                    <p class={props.clamp ? 'item-text clamp' : 'item-text'}>{props.shown.text}</p>
                </Show>
            }
        >
            <div class={props.clamp ? 'item-body body prose clamp' : 'item-body body prose'} innerHTML={props.shown.body_html ?? ''} />
        </Show>
    );
}

/** A file as a link to download it, with its size. */
function FileLink(props: { m: Media }): JSX.Element {
    const size = () => fileSize(props.m.size);
    return (
        <a class="file-link" href={props.m.download_url} download={props.m.original_name}>
            <span class="file-name">{props.m.original_name}</span>
            <span class="muted">{t(`web.size.${size()[1]}`, { n: size()[0] })}</span>
        </a>
    );
}

/**
 * What is attached: pictures as a grid of buttons that open the viewer (`open`, when the page has one) or of
 * links to the item's page; videos and sound with the browser's controls, loaded when played; files as links.
 */
export function MediaList(props: { media: Media[]; alt: string; href?: string | null; open?: (index: number) => void; large?: boolean }): JSX.Element {
    const pictures = () => props.media.filter((m) => m.kind === 'image' && mediaUrl(m, 'thumb'));
    const others = () => props.media.filter((m) => !(m.kind === 'image' && mediaUrl(m, 'thumb')));
    const picture = (m: Media, i: number) => {
        const label = () => (pictures().length > 1 ? t('web.media.nth', { n: i + 1, of: pictures().length }) : t('web.media.one'));
        const img = () => (
            <img src={mediaUrl(m, props.large && pictures().length === 1 ? 'large' : 'medium')} alt={props.alt || label()} width={m.width ?? undefined} height={m.height ?? undefined} loading="lazy" />
        );
        return (
            <li class="u-media-well">
                <Show
                    when={props.open}
                    fallback={
                        <Show when={props.href} fallback={img()}>
                            <a href={props.href ?? ''} aria-label={label()}>
                                {img()}
                            </a>
                        </Show>
                    }
                >
                    <button type="button" class="media-open" data-ui="media-open" aria-haspopup="dialog" aria-label={t('web.media.open', { which: label() })} onClick={() => props.open?.(i)}>
                        {img()}
                    </button>
                </Show>
            </li>
        );
    };
    return (
        <Show when={props.media.length}>
            <div class="item-media">
                <Show when={pictures().length}>
                    <ul class="pictures" data-count={Math.min(pictures().length, 4)}>
                        <For each={pictures()}>{(m, i) => picture(m, i())}</For>
                    </ul>
                </Show>
                <For each={others()}>
                    {(m) => {
                        const dur = formatDuration((m as { duration_ms?: number | null }).duration_ms);
                        return m.kind === 'video' && mediaUrl(m, 'mp4') ? (
                            <div class="u-media-well video-well">
                                <video controls preload="none" src={mediaUrl(m, 'mp4')} poster={mediaUrl(m, 'poster') || undefined} />
                                <Show when={dur}>
                                    <span class="u-duration-badge">{dur}</span>
                                </Show>
                            </div>
                        ) : m.kind === 'audio' ? (
                            <audio controls preload="none" src={m.url} />
                        ) : (
                            <FileLink m={m} />
                        );
                    }}
                </For>
            </div>
        </Show>
    );
}

/** Previews of the links in an item's text: each a link out, in a new tab, that tells the other site nothing. */
export function Links(props: { links: LinkPreview[] }): JSX.Element {
    const shown = () => props.links.filter(hasPreview);
    return (
        <For each={shown()}>
            {(l) => (
                <a class="link-preview" data-ui="link-preview" href={safeUrl(l.url) ?? ''} target="_blank" rel="noopener noreferrer nofollow">
                    <Show when={l.image}>{(image) => <img src={image().path} alt="" width={image().width} height={image().height} loading="lazy" />}</Show>
                    <span class="link-words">
                        <span class="link-title">{l.title || l.host}</span>
                        <Show when={l.description}>
                            <span class="link-description">{l.description}</span>
                        </Show>
                        <span class="muted">{l.site_name || l.host}</span>
                    </span>
                </a>
            )}
        </For>
    );
}

/** A video on another site, by its address: there to be watched, in a new tab. */
export function Embed(props: { url: string | null | undefined }): JSX.Element {
    return (
        <Show when={props.url}>
            {(url) => (
                <a class="link-preview" data-ui="embed-link" href={url()} target="_blank" rel="noopener noreferrer nofollow">
                    <span class="link-words">
                        <span class="link-title">{url()}</span>
                    </span>
                </a>
            )}
        </Show>
    );
}

/** The counts, in words: only the ones that aren't zero. A link to the comments when the page has them. */
export function Counts(props: { shown: Shown; commentsHref?: string | null }): JSX.Element {
    // Where the viewer has the action row (seams.tsx), its controls carry their own counts: only what it has no control for is said here.
    const bar = () => props.shown.may !== null;
    // The first view is the viewer's own, counted while they read (seen.ts): a line that wasn't there when the item came
    // would push the actions down from under the pointer, so it waits for the next visit.
    const viewed = createMemo<{ id: string; any: boolean }>((was) => (was?.id === props.shown.id ? was : { id: props.shown.id, any: (props.shown.counts.views ?? 0) > 0 }));
    const c = () => (bar() ? { reactions: 0, comments: 0, reposts: null, views: viewed().any ? props.shown.counts.views : null } : props.shown.counts);
    const any = () => c().reactions > 0 || c().comments > 0 || (c().reposts ?? 0) > 0 || (c().views ?? 0) > 0;
    return (
        <Show when={any()}>
            <p class="item-counts muted" data-ui="item-counts">
                <Show when={c().reactions > 0}>
                    <span data-count="reactions">{t('web.item.reactions', { count: c().reactions })}</span>
                </Show>
                <Show when={c().comments > 0}>
                    <Show when={props.commentsHref} fallback={<span data-count="comments">{t('web.item.comments', { count: c().comments })}</span>}>
                        <a data-count="comments" href={props.commentsHref ?? ''}>
                            {t('web.item.comments', { count: c().comments })}
                        </a>
                    </Show>
                </Show>
                <Show when={(c().reposts ?? 0) > 0}>
                    <span data-count="reposts">{t('web.item.reposts', { count: c().reposts ?? 0 })}</span>
                </Show>
                <Show when={(c().views ?? 0) > 0}>
                    <span data-count="views">{t('web.item.views', { count: c().views ?? 0 })}</span>
                </Show>
            </p>
        </Show>
    );
}

/** The name of a kind of item; for one the app has no word for, the kind as the API names it. */
export const kindName = (kind: string): string => (has(`web.kind.${kind}`) ? t(`web.kind.${kind}`) : t('web.kind.other', { kind }));
