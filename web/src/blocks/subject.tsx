/**
 * What a page is about, at the head of its header (docs/web-controls.md, "A context's header"): a person, an
 * organization, a group or an event, each with its picture, its name and a line of facts where a section has its icon
 * and title, and its own sections as the tabs. The same for all of them, so a new kind of context (spaces) is a line in
 * `KINDS` and its facts.
 *
 * Here is what everyone sees, a guest and a member until their own code is in: the twin of
 * crates/una-web/templates/subject.html. What a member may do there is the kinds' own headers
 * (profiles/header.tsx, groups/header.tsx, member/item.tsx's `eventSubject`), which build on `Lead`.
 */
import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { profilePaths } from '../app/embedded';
import type { ResolvedPage, Schemas } from '../app/api';
import { t } from '../app/i18n';
import { initial, mediaSrc } from './parts';
import { dayIn, moment } from './when';

export type SubjectKind = 'profile' | 'group' | 'event';
type ResolvedBlock = Schemas['ResolvedBlock'];
type Size = () => 'mini' | 'small';

/** One of a subject's sections, or a tab added to its page. */
export type HeadTab = { id: string; href: string; label: string; icon?: string | null; count?: number | null; current: boolean };

/** What a page about something puts in its header (member/page-header.tsx). Its functions are read where they are drawn. */
export type Subject = {
    kind: SubjectKind;
    id: string;
    /** How the viewer stands with it (a group's member, outside it), for the header's `data-standing`. */
    standing?: () => string;
    /** The path of its cover's image, when it has one. */
    cover: () => string | null | undefined;
    /** On the cover, for those who may change it (profiles/cover-button.tsx). Not drawn where there is no cover. */
    onCover?: () => JSX.Element;
    lead: () => JSX.Element;
    actions?: (size: Size) => JSX.Element;
    /** Under the title's line at full size: words about it, an invitation. */
    under?: () => JSX.Element;
    tabs: () => HeadTab[];
    /** What names its tabs to a screen reader. */
    label: () => string;
    /** One of the tabs, `plain`, with what it needs of its own (an added tab's menu): `render` gives the same link more. */
    tab?: (tab: () => HeadTab, plain: JSX.Element, render: (more: JSX.HTMLAttributes<HTMLAnchorElement>) => JSX.Element) => JSX.Element;
    /** After the last tab: the button that adds one. */
    end?: (size: Size) => JSX.Element;
};

/** The block that says what a page is about, and what that is. */
const KINDS: Record<string, SubjectKind> = { 'identity.profile': 'profile', 'groups.view': 'group', 'events.view': 'event' };

/**
 * The block a page about something is headed by: its main column's profile, group or event that the address names. Null
 * for any other page, one that only shows somebody's profile among its blocks included. As the server's `subject::block`.
 */
export function subjectBlock(page: ResolvedPage): { kind: SubjectKind; block: ResolvedBlock } | null {
    for (const cell of page.cells) {
        if (/^(side|left|right)/.test(cell.name)) continue;
        for (const block of cell.blocks) {
            const kind = KINDS[block.kind];
            if (kind && !block.error && !!page.params.id && (block.data as { id?: string } | null)?.id === page.params.id) return { kind, block };
        }
    }
    return null;
}

/** Its picture, or its name's first letter (an event's: its day), its name as the page's heading, and its facts. */
export function Lead(props: { kind: SubjectKind; name: string; picture?: string | null; starts?: { month: string; day: string } | null; online?: boolean; level?: 1 | 3; children?: JSX.Element }): JSX.Element {
    return (
        <div class="page-head-lead">
            <span class="page-head-face" data-kind={props.kind} data-online={props.online ? '' : undefined} aria-hidden="true">
                <Show
                    when={props.starts}
                    fallback={
                        <Show when={props.picture} fallback={initial(props.name)}>
                            <img src={`${props.picture}?size=medium`} alt="" />
                        </Show>
                    }
                >
                    {(on) => (
                        <>
                            <span class="page-head-month">{on().month}</span>
                            <span class="page-head-day">{on().day}</span>
                        </>
                    )}
                </Show>
            </span>
            <div class="page-head-names">
                <Show when={props.level === 3} fallback={<h1 class="page-head-title">{props.name}</h1>}>
                    <h3 class="page-head-title">{props.name}</h3>
                </Show>
                <p class="page-head-facts">{props.children}</p>
            </div>
        </div>
    );
}

/** The parts of an event's page that are a tab each, by the block each shows; its details come first. */
const EVENT_PARTS = { attendees: 'events.attendees', comments: 'social.comments' } as const;
export type EventPart = 'details' | keyof typeof EVENT_PARTS;

/** Whether `kind` is shown under `part`: a block that is no other part's is among the details. */
export const inPart = (kind: string, part: EventPart): boolean => (part === 'details' ? !(Object.values(EVENT_PARTS) as string[]).includes(kind) : EVENT_PARTS[part] === kind);

/**
 * The page and the part of an event an address names: `/events/12/attendees`, or `#comments` and `#comment-7`, which
 * links to its discussion have always had. Null for any other address.
 */
export function eventAt(pathname: string, hash = ''): { page: string; part: EventPart } | null {
    const found = /^(\/events\/\d+)(?:\/(attendees|comments))?\/?$/.exec(pathname);
    if (!found) return null;
    return { page: found[1]!, part: (found[2] as EventPart | undefined) ?? (/^#comments?\b/.test(hash) ? 'comments' : 'details') };
}

/** An event's tabs: its details, and each other part its page has a block for (every one while the page is asked for). With none of them there is nothing to choose. */
export function eventTabs(page: ResolvedPage | null, at: { page: string; part: EventPart }): HeadTab[] {
    const has = (kind: string) => !page || page.cells.some((c) => !/^(side|left|right)/.test(c.name) && c.blocks.some((b) => b.kind === kind && !b.error && b.data != null));
    const parts = (['attendees', 'comments'] as const).filter((p) => has(EVENT_PARTS[p]));
    if (!parts.length) return [];
    return (['details', ...parts] as const).map((p) => ({ id: p, href: p === 'details' ? at.page : `${at.page}/${p}`, label: t(`web.event.section.${p}`), current: at.part === p }));
}

/** The part of an event's page shown at `at`: its details when the page has no block for the one named. */
export const eventPart = (page: ResolvedPage, at: { pathname: string; hash: string }): EventPart => {
    const named = eventAt(at.pathname, at.hash) ?? { page: at.pathname, part: 'details' as const };
    return eventTabs(page, named).some((tab) => tab.id === named.part) ? named.part : 'details';
};

/** The page and the added tab an address names: `/people/12/tabs/7` is `/people/12`'s tab 7. Null for any other address. */
export function tabAt(pathname: string): { page: string; tab: string } | null {
    const found = /^(\/([a-z0-9-]+)\/\d+)\/tabs\/(\d+)\/?$/.exec(pathname);
    return found && Object.values(profilePaths()).includes(found[2]!) ? { page: found[1]!, tab: found[3]! } : null;
}

/** What each kind of list is marked with, as its section is. */
const LIST_ICONS: Record<string, string> = {
    'posts.list': 'file-text',
    'discussions.list': 'messages-square',
    'photos.list': 'camera',
    'videos.list': 'film',
    'files.list': 'file',
    'albums.list': 'images',
    'events.list': 'calendar',
};

const trimmed = (path: string) => path.replace(/\/+$/, '');

/** The tabs added to a profile's or a group's page, for everyone who sees it. */
export const addedTabs = (page: ResolvedPage, pathname: string): HeadTab[] =>
    (page.profile_tabs?.items ?? []).map((tab) => ({ id: tab.id, href: tab.path, label: tab.name, icon: LIST_ICONS[tab.kind], current: trimmed(pathname) === tab.path }));

/** The day tile of an event, in its own time zone, as its times are written. */
const tile = (e: Schemas['Event']) => {
    const [, month, day] = dayIn(e.starts_at, e.timezone).split('-').map(Number);
    return { month: t(`web.month.short.${month}`), day: String(day) };
};

/**
 * What a page about something shows in its main column at `at`, of `blocks`, as the server's `public_blocks`: an added
 * tab's list alone, or without the person or the group its header is, or the part of an event the address names.
 */
export function mainBlocks(page: ResolvedPage, blocks: ResolvedBlock[], at: { pathname: string; hash: string }): ResolvedBlock[] {
    const tabs = page.profile_tabs;
    if (tabs?.shown) return tabs.list ? [{ ...tabs.list, title: '', title_key: null }] : [];
    const head = subjectBlock(page);
    if (head?.kind !== 'event') return head ? blocks.filter((b) => b !== head.block) : blocks;
    const part = eventPart(page, at);
    return blocks.filter((b) => inPart(b.kind, part));
}

/** What everyone sees of a page's subject. `page` and `pathname` are read as they change. */
export function plainSubject(page: () => ResolvedPage, at: { pathname: string; hash: string }): Subject | null {
    const found = subjectBlock(page());
    if (!found) return null;
    const { kind } = found;
    const data = <T,>() => (subjectBlock(page())?.block ?? found.block).data as T;
    const base = { kind, id: page().params.id! };
    if (kind === 'event') {
        const event = () => data<Schemas['Event']>();
        return {
            ...base,
            cover: () => mediaSrc(event().cover, 'large'),
            lead: () => (
                <Lead kind={kind} name={event().title} starts={tile(event())}>
                    <time datetime={event().starts_at}>{(event().all_day ? dayIn : moment)(event().starts_at, event().timezone)}</time>
                    <Show when={event().location}>
                        <span>{event().location}</span>
                    </Show>
                    <Show when={event().going_count > 0}>
                        <span>
                            {t('web.event.going')}: {event().going_count}
                        </span>
                    </Show>
                </Lead>
            ),
            tabs: () => eventTabs(page(), { page: eventAt(at.pathname)?.page ?? at.pathname, part: eventPart(page(), at) }),
            label: () => t('web.event.sections'),
        };
    }
    const profile = () => data<Schemas['Profile'] & Partial<Schemas['Group']>>();
    return {
        ...base,
        cover: () => profile().cover && `${profile().cover}?size=large`,
        lead: () => (
            <Lead kind={kind} name={profile().display_name} picture={profile().avatar}>
                <Show when={kind === 'group'} fallback={<Show when={profile().handle}>{<span>@{profile().handle}</span>}</Show>}>
                    <span>{t(`form.groups.visibility.${profile().visibility}`)}</span>
                    <span>
                        {t('web.groups.section.members')}: {profile().member_count}
                    </span>
                </Show>
            </Lead>
        ),
        under: () => (
            <Show when={profile().about}>
                <p class="page-head-about">{profile().about}</p>
            </Show>
        ),
        // Alone, the page's own tab leads nowhere.
        tabs: () => {
            const added = addedTabs(page(), at.pathname);
            const own = trimmed(added[0]?.href.replace(/\/tabs\/\d+$/, '') ?? '');
            return added.length ? [{ id: 'timeline', href: own, label: t('web.profile.section.timeline'), current: !added.some((tab) => tab.current) }, ...added] : [];
        },
        label: () => t(kind === 'group' ? 'web.groups.sections' : 'web.profile.sections'),
    };
}
