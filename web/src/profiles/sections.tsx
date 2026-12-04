/**
 * A profile's sections (docs/web-member-profiles.md, "Sections"), shown in
 * place of its timeline when the address names one (`/people/12/about`,
 * address.ts):
 *
 * - **About**: the profile's own words, when it joined, and its fields as
 *   the viewer may see them (`GET /profiles/{id}/info`).
 * - **Content**: what it wrote, by kind, each kind its module's list with
 *   `author=` (posts, discussions, photos, videos, files, events, albums),
 *   drawn by the components the layout's lists use.
 * - **Followers**, **Following**, **Friends**: `GET /profiles/{id}/…`, a
 *   `Page` of connected profiles with since when, each row with the
 *   actions una-rs says it offers (`profile_row`).
 *
 * Every list is keyset-paged: the first page when the section opens, then a
 * button for the next, which keeps focus on the first of the new rows and
 * says how many came in a polite live region. A section the viewer may not
 * see (`403 profile_restricted`) says so in the catalog's words; a kind
 * whose module is off (`404`) is an empty list.
 *
 * A lazy chunk, loaded when a section is first opened.
 */
import { createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, Problem, type Schemas } from '../app/api';
import { t } from '../app/i18n';
import { problemText } from '../app/problems';
import { arrive } from '../app/transition';
// The layout's own list components, by the kinds of their blocks: through the registry, whose chunk the member's
// page has already loaded (importing one of its modules alone would split it off the guests' takeover).
import { BLOCKS } from '../blocks/registry';
import { itemPath } from '../member/model';
import * as api from './api';
import { CONTENT_KINDS, sectionHref, type ContentKind, type Section } from './address';
import { sectionPath } from './logic';
import { PeopleList } from './people-list';
import './profiles.css';

const KEEP_SCROLL = { noscroll: '' } as Record<string, string>;

/** `fields`: whether About lists the profile's fields; not when the page shows its Info block already. */
export function ProfileSection(props: { profile: api.Profile; section: Section; kind: ContentKind; path: string; fields: boolean }): JSX.Element {
    return (
        <section class="profile-section" data-ui="profile-section" data-section={props.section} aria-labelledby="profile-section-title">
            <h2 class="block-title" id="profile-section-title">
                {t(`web.profile.section.${props.section}`)}
            </h2>
            <Show when={props.section === 'about'}>
                <About profile={props.profile} fields={props.fields} />
            </Show>
            <Show when={props.section === 'content'}>
                <nav class="profile-kinds" aria-label={t('web.profile.kinds')} data-ui="profile-kinds">
                    <For each={CONTENT_KINDS}>
                        {(k) => (
                            <a class="button chip" href={sectionHref(props.path, 'content', k)} {...KEEP_SCROLL} data-kind={k} aria-current={props.kind === k ? 'page' : undefined}>
                                {t(`web.profile.kind.${k}`)}
                            </a>
                        )}
                    </For>
                </nav>
                <Show when={props.kind} keyed>
                    {(kind) => <Paged profile={props.profile.id} section="content" kind={kind} />}
                </Show>
            </Show>
            <Show when={props.section === 'followers' || props.section === 'following' || props.section === 'friends' ? props.section : null} keyed>
                {(s) => <Paged profile={props.profile.id} section={s} kind="posts" />}
            </Show>
        </section>
    );
}

function About(props: { profile: api.Profile; fields: boolean }): JSX.Element {
    const [fields, setFields] = createSignal<api.ProfileInfo | null>(null);
    const [failed, setFailed] = createSignal<unknown>(null);
    if (props.fields) void api.info(props.profile.id).then(setFields, setFailed);
    const joined = () => new Intl.DateTimeFormat(document.documentElement.lang || undefined, { dateStyle: 'long' }).format(new Date(props.profile.created_at));
    return (
        <div class="profile-about" data-ui="profile-about">
            <Show when={props.profile.about} fallback={<p class="muted">{t('web.profile.about.none')}</p>}>
                <p class="about">{props.profile.about}</p>
            </Show>
            <p class="muted" data-ui="profile-joined">
                <time datetime={props.profile.created_at}>{t('web.profile.joined', { date: joined() })}</time>
            </p>
            <Show when={failed()}>
                <p class="form-error" role="alert">
                    {problemText(failed())}
                </p>
            </Show>
            <Show when={fields()?.fields.length}>
                <Listed kind="fields.profile_info" data={fields()} />
            </Show>
        </div>
    );
}

/** A row of a list: an item, or a connection (`{ profile, since }`), which has no id of its own. */
type Row = { id?: string; profile?: { id: string } };
const keyOf = (r: Row): string => r.id ?? r.profile?.id ?? '';
type Page = { items: Row[]; next_cursor: string | null };

/** First page held per (profile, section, kind) so tab switches draw real rows synchronously inside the section slide, then refresh quietly. */
const HELD_MAX = 24;
const held = new Map<string, Page>();
function rememberPage(key: string, page: Page) {
    held.delete(key);
    held.set(key, page);
    if (held.size > HELD_MAX) held.delete(held.keys().next().value!);
}

/** One section's list, page by page. */
function Paged(props: { profile: string; section: Section; kind: ContentKind }): JSX.Element {
    const cacheKey = `${props.profile}:${props.section}:${props.kind}`;
    const cached = held.get(cacheKey);
    const [items, setItems] = createSignal<Row[]>(cached?.items ?? []);
    const [next, setNext] = createSignal<string | null>(cached?.next_cursor ?? null);
    const [loading, setLoading] = createSignal(!cached);
    const [done, setDone] = createSignal(!!cached);
    const [failed, setFailed] = createSignal<unknown>(null);
    const [said, setSaid] = createSignal('');
    let list: HTMLDivElement | undefined;

    const more = async (pressed: boolean) => {
        const path = sectionPath(props.profile, props.section, props.kind, pressed ? next() : null);
        if (!path) return;
        const cold = !pressed && !cached;
        if (pressed || cold) setLoading(true);
        setFailed(null);
        const req = get<Page>(path);
        const apply = (page: Page) => {
            if (!pressed) {
                rememberPage(cacheKey, page);
                setItems(page.items);
            } else {
                const seen = new Set(items().map(keyOf));
                const added = page.items.filter((i) => !seen.has(keyOf(i)));
                setItems([...items(), ...added]);
                setSaid(added.length ? t('web.profile.list.loaded', { count: added.length }) : t('web.feed.end'));
                const first = added[0];
                if (first) queueMicrotask(() => requestAnimationFrame(() => list?.querySelector<HTMLElement>(`[data-id="${CSS.escape(keyOf(first))}"] a`)?.focus()));
            }
            setNext(page.next_cursor);
            setLoading(false);
            setDone(true);
        };
        const fail = (e: unknown) => {
            // A kind whose module is off has no list: nothing to show.
            if (e instanceof Problem && e.status === 404 && props.section === 'content') setNext(null);
            else setFailed(e);
            setLoading(false);
            setDone(true);
        };
        if (cold) {
            // Cold first load: hold the transition until rows arrive (if within READY_MS) rather than sliding an empty list and popping rows mid-motion.
            let res: Page | undefined;
            let err: unknown;
            let ok = false;
            const settled = req.then(
                (p) => {
                    res = p;
                    ok = true;
                },
                (e) => {
                    err = e;
                },
            );
            arrive(settled, () => {
                if (ok && res) apply(res);
                else fail(err);
            });
            return;
        }
        try {
            apply(await req);
        } catch (e) {
            fail(e);
        }
    };
    queueMicrotask(() => void more(false));

    const people = props.section === 'followers' || props.section === 'following' || props.section === 'friends';
    const view = (c: Schemas['Connected']) => ({ profile: c.profile, actions: c.actions, note: t('web.profile.since', { date: new Date(c.since).toLocaleDateString(document.documentElement.lang || undefined) }) });
    const block = (data: Page): JSX.Element => {
        const b = { kind: `${props.kind}.list` };
        switch (props.section) {
            default:
                if (props.kind === 'posts' || props.kind === 'discussions' || props.kind === 'photos' || props.kind === 'videos' || props.kind === 'files') return <Listed kind={b.kind} data={data} />;
                return <Titles kind={props.kind === 'events' ? 'event' : 'album'} items={data.items as unknown as Titled[]} />;
        }
    };

    return (
        <div class="profile-list" data-ui="profile-list" data-list={props.section === 'content' ? props.kind : props.section} aria-busy={loading() ? 'true' : undefined} ref={(el: HTMLDivElement) => (list = el)}>
            <Show when={loading() && !done()}>
                <div aria-busy="true" />
            </Show>
            <p class="visually-hidden" role="status" aria-live="polite">
                {said()}
            </p>
            <Show when={failed()}>
                <p class="form-error" role="alert" data-ui="profile-list-error">
                    {failed() instanceof Problem && (failed() as Problem).code === 'profile_restricted' ? t('problem.profile_restricted') : problemText(failed())}
                </p>
            </Show>
            <Show when={items().length} fallback={<Show when={done() && !failed()}>{<p class="muted" data-ui="profile-list-empty">{t('web.feed.empty')}</p>}</Show>}>
                {/* Connections as one list whose rows stay as they are when more come, their actions where they were left. */}
                {people ? <PeopleList label={t(`web.profile.section.${props.section}`)} rows={items() as unknown as Schemas['Connected'][]} view={view} /> : block({ items: items(), next_cursor: next() })}
            </Show>
            <Show when={next() || (failed() && !items().length)}>
                <div class="feed-more">
                    <button type="button" class="button" data-ui="profile-list-more" aria-disabled={loading() ? 'true' : undefined} onClick={() => loading() || void more(true)}>
                        {loading() ? t('web.feed.loading') : failed() ? t('web.retry') : t('web.profile.list.more')}
                    </button>
                </div>
            </Show>
        </div>
    );
}

/** A block's data drawn by the layout's component for its kind. */
function Listed(props: { kind: string; data: unknown }): JSX.Element {
    const Component = BLOCKS[props.kind];
    return Component ? <Component block={{ kind: props.kind, title: '', data: props.data }} /> : null;
}

type Titled = { id: string; title: string; starts_at?: string; published_at?: string | null; created_at: string };

/** Events and albums, which the layout's lists have no component for: each its title as a link and its day. */
function Titles(props: { kind: 'event' | 'album'; items: Titled[] }): JSX.Element {
    const day = (x: Titled) => x.starts_at ?? x.published_at ?? x.created_at;
    return (
        <ul class="cards">
            <For each={props.items}>
                {(x) => (
                    <li>
                        <article class="item" data-id={x.id}>
                            <h3>
                                <a href={itemPath(props.kind, x.id) ?? ''}>{x.title}</a>
                            </h3>
                            <p class="muted">
                                <time datetime={day(x)}>{new Date(day(x)).toLocaleDateString(document.documentElement.lang || undefined)}</time>
                            </p>
                        </article>
                    </li>
                )}
            </For>
        </ul>
    );
}
