/**
 * The search page (docs/web-member-search.md), for members and guests alike:
 * `/search?q=` with everything found at once, and a tab for each kind
 * (`&kind=people`, `groups`, `feed-posts`, `posts`, …), each its own
 * address, so Back, a shared link and the palette land on it.
 *
 * - The field searches when submitted (Enter or the button), as a new
 *   entry in the tab's history; the palette suggests as one types, this
 *   page answers. Fewer than two characters ask nothing and say so.
 * - Everything: the best few people and groups, each with "See all", and
 *   content of every kind, newest first, a page at a time.
 * - A kind's tab: its list a page at a time (`GET /search/people`, `GET
 *   /groups?q=`, `GET /search/content?kind=`). People and groups are the
 *   lists' own rows, with what their row menus offer (rows/actions.tsx);
 *   content is a row of its kind, title, words and who and when, the
 *   searched words marked.
 * - Tabs are the kinds this site has (`GET /system/discovery`'s modules).
 * - Without words, the searches this browser made last, for the account
 *   signed in (or a guest), which may be removed one by one or all at once.
 *
 * Una-rs decides what each viewer finds (visibility, blocks); this shows it.
 * A lazy chunk, loaded on `/search` alone.
 */
import { createEffect, createMemo, createSignal, createUniqueId, For, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { navigate, useLocation } from '../app/router';
import { me } from '../app/session';
import { recall, remember } from '../app/storage';
import { useTitle } from '../frame/title';
import { GroupCard } from '../groups/list';
import type { Group } from '../groups/model';
import { CardGlyph, kindGlyph } from '../cards/glyphs';
import { kindName, When } from '../member/parts';
import { profilePath } from '../app/embedded';
import { PeopleList } from '../profiles/people-list';
import type { After } from '../rows/logic';
import * as api from './api';
import { addPage, hitRow, isContent, marked, PREVIEW, recalled, recentKey, tabsFor, withoutSearch, withSearch, wordsOf, type Hit, type HitRow, type Paged } from './model';
import { clean, searchable, searchAt, searchPath, TABS, MAX_LENGTH, type Search as At, type Tab } from './routes';
import '../member/member.css';
import '../profiles/profiles.css';
import './search.css';
import { Busy } from '../ui/wait';

type Row = Schemas['ProfileRow'];
const tabWords = (tab: Tab) => t(`web.search.tab.${tab.replace('-', '_')}`);

export function Search(): JSX.Element {
    const location = useLocation();
    const at = createMemo((): At => searchAt(location.pathname, location.search) ?? { q: '', tab: 'all' });
    // A search sent again with the same words asks again: the address alone wouldn't change.
    const [turn, setTurn] = createSignal(0);
    const [short, setShort] = createSignal(false);
    const [tabs, setTabs] = createSignal<Tab[] | null>(null);
    void api.siteModules().then((m) => setTabs(tabsFor(TABS, m)));
    useTitle(() => (at().q ? t('web.search.title_for', { query: at().q }) : t('page.search')));
    const field = createUniqueId();
    let input: HTMLInputElement | undefined;

    // The searches this browser keeps, for whoever is signed in.
    const key = () => recentKey(me()?.account.id);
    const [recent, setRecent] = createSignal<string[]>(recalled(recall(key())));
    createEffect(key, (k) => {
        setRecent(recalled(recall(k)));
    });
    const keep = (list: string[]) => {
        setRecent(list);
        remember(key(), list.length ? JSON.stringify(list) : null);
    };
    createEffect(
        () => at().q,
        (q) => {
            if (searchable(q)) keep(withSearch(recalled(recall(key())), q));
        },
    );

    // The field shows the address's words when the address changes (Back, a tab, the palette), and is the
    // member's otherwise: set here, not as an attribute, which would be set again with the others it is drawn with.
    createEffect(
        () => at().q,
        (q) => {
            if (input && input.value !== q) input.value = q;
        },
    );

    const submit = (e: SubmitEvent) => {
        e.preventDefault();
        const q = clean(input?.value ?? '');
        if (q && !searchable(q)) {
            setShort(true);
            return;
        }
        setShort(false);
        const to = searchPath(q, q ? at().tab : 'all');
        if (to === location.pathname + location.search) setTurn(turn() + 1);
        else navigate(to);
    };

    const shown = () => searchable(at().q);
    return (
        <div class="page narrow search-page" data-ui="search" data-kind={at().tab}>
            <h1 class="search-title">{t('page.search')}</h1>
            <form role="search" class="search-form" data-ui="search-form" onSubmit={submit}>
                <label class="visually-hidden" for={field}>
                    {t('web.search.field')}
                </label>
                <input
                    ref={(el: HTMLInputElement) => (input = el)}
                    class="ui-input"
                    id={field}
                    name="q"
                    type="search"
                    autocomplete="off"
                    enterkeyhint="search"
                    maxlength={MAX_LENGTH}
                    data-ui="search-field"
                    placeholder={t('web.search.placeholder')}
                    aria-describedby={short() ? `${field}-short` : undefined}
                    onInput={() => setShort(false)}
                />
                <button type="submit" class="button primary" data-ui="search-submit">
                    {t('web.search.submit')}
                </button>
            </form>
            <Show when={short()}>
                <p class="form-error" id={`${field}-short`} role="alert" data-ui="search-short">
                    {t('web.search.min')}
                </p>
            </Show>
            <Show when={shown()} fallback={<Recent list={recent()} keep={keep} focusField={() => input?.focus()} />}>
                <Show when={tabs()}>
                    {(list) => (
                        <nav class="u-tabs search-kinds" data-variant="capsule" aria-label={t('web.search.kinds')} data-ui="search-kinds" data-vt-nav data-vt-indicator="none">
                            <For each={list()}>
                                {(tab) => (
                                    <a class="u-tab" href={searchPath(at().q, tab)} data-kind={tab} aria-current={tab === at().tab ? 'page' : undefined}>
                                        <span>{tabWords(tab)}</span>
                                    </a>
                                )}
                            </For>
                        </nav>
                    )}
                </Show>
                <Show when={`${at().q}\n${at().tab}\n${turn()}`} keyed>
                    {(_shown) => {
                        const { q, tab } = at();
                        return tab === 'all' ? <Everything q={q} /> : <Kind q={q} tab={tab} />;
                    }}
                </Show>
            </Show>
        </div>
    );
}

/** The searches this browser made last: each a link to it again, each removable, all clearable. */
function Recent(props: { list: string[]; keep: (list: string[]) => void; focusField: () => void }): JSX.Element {
    const [said, setSaid] = createSignal('');
    let root: HTMLUListElement | undefined;
    const remove = (q: string, index: number) => {
        const next = withoutSearch(props.list, q);
        props.keep(next);
        setSaid(t('web.search.recent.removed', { query: q }));
        // Focus to the row that took its place, or the one before; the field once none is left.
        queueMicrotask(() => {
            const links = root?.querySelectorAll<HTMLElement>('[data-ui="search-recent-item"] a');
            const to = links?.[Math.min(index, links.length - 1)];
            if (to) to.focus();
            else props.focusField();
        });
    };
    return (
        <>
            <p class="visually-hidden" role="status" aria-live="polite">
                {said()}
            </p>
            <Show when={props.list.length} fallback={<p class="muted search-hint" data-ui="search-hint">{t('web.search.hint')}</p>}>
                <section class="search-section search-recent" data-ui="search-recent" aria-labelledby="search-recent-title">
                    <div class="search-section-head">
                        <h2 id="search-recent-title">{t('web.search.recent')}</h2>
                        <button
                            type="button"
                            class="button small"
                            data-ui="search-recent-clear"
                            onClick={() => {
                                props.keep([]);
                                setSaid(t('web.search.recent.cleared'));
                                props.focusField();
                            }}
                        >
                            {t('web.search.recent.clear')}
                        </button>
                    </div>
                    <ul class="search-recent-list" ref={(el: HTMLUListElement) => (root = el)}>
                        <For each={props.list}>
                            {(q, i) => (
                                <li data-ui="search-recent-item">
                                    <a href={searchPath(q)}>{q}</a>
                                    <button type="button" class="button ghost icon small" data-ui="search-recent-remove" aria-label={t('web.search.recent.remove', { query: q })} onClick={() => remove(q, i())}>
                                        <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
                                            <path d="M18 6 6 18M6 6l12 12" />
                                        </svg>
                                    </button>
                                </li>
                            )}
                        </For>
                    </ul>
                </section>
            </Show>
        </>
    );
}

/**
 * A list read a page at a time by `load`: what it holds, whether it failed, and `more`, which asks for the next page
 * and moves focus to the first row it added (in `root`, by `first`, a row's selector).
 */
function paged<T extends { id: string }>(load: (cursor: string | null) => Promise<{ items: T[]; next_cursor: string | null }>) {
    const [list, setList] = createSignal<Paged<T> | null>(null);
    const [failed, setFailed] = createSignal<unknown>(null);
    const [loading, setLoading] = createSignal(false);
    const [said, setSaid] = createSignal('');
    let alive = true;
    onCleanup(() => (alive = false));
    async function more(root?: HTMLElement, first?: string) {
        if (loading()) return;
        const before = list();
        setLoading(true);
        setFailed(null);
        try {
            const page = await load(before?.next ?? null);
            if (!alive) return;
            setList(addPage(before, page));
            if (before) {
                setSaid(t('web.profile.list.loaded', { count: page.items.length }));
                queueMicrotask(() => root?.querySelectorAll<HTMLElement>(first ?? 'a')[before.items.length]?.focus());
            }
        } catch (e) {
            if (alive) setFailed(e);
        } finally {
            if (alive) setLoading(false);
        }
    }
    const gone = (id: string) => setList((l) => l && { ...l, items: l.items.filter((x) => x.id !== id) });
    return { list, failed, loading, said, more, gone };
}

/** A failed list's words and Try again. */
function Failed(props: { error: unknown; retry: () => void }): JSX.Element {
    return (
        <div class="search-failed" data-ui="search-failed">
            <p class="form-error" role="alert">
                {problemText(props.error)}
            </p>
            <button type="button" class="button small" onClick={props.retry}>
                {t('web.retry')}
            </button>
        </div>
    );
}

/** "Show more", while there is more. */
function More(props: { list: { next: string | null } | null; loading: boolean; more: () => void }): JSX.Element {
    return (
        <Show when={props.list?.next}>
            <div class="search-more">
                <button type="button" class="button" data-ui="search-more" aria-disabled={props.loading ? 'true' : undefined} onClick={props.more}>
                    {props.loading ? <Busy>{t('web.feed.loading')}</Busy> : t('web.search.more')}
                </button>
            </div>
        </Show>
    );
}

/** A group a row's Join let the viewer into: said in a toast, as the groups list says it. */
function joined(action: string, after: After, answer: unknown) {
    if (action === 'groups.join' && after === null && answer) notify({ title: t('web.groups.joined'), kind: 'success' });
}

function PeopleRows(props: { rows: Row[]; label: string; onGone: (id: string) => void }): JSX.Element {
    return <PeopleList rows={props.rows} view={(p: Row) => ({ profile: p, actions: p.actions })} label={props.label} onGone={(p: Row) => props.onGone(p.id)} />;
}

function GroupRows(props: { rows: Group[]; label: string }): JSX.Element {
    return (
        <ul class="profile-grid group-cards" aria-label={props.label} data-ui="search-groups">
            <For each={props.rows}>{(g) => <GroupCard group={g} row={g} onSettled={joined} />}</For>
        </ul>
    );
}

/** Everything at once: the best few people and groups, then content of every kind, newest first. */
function Everything(props: { q: string }): JSX.Element {
    const words = wordsOf(props.q);
    const people = paged((cursor) => api.people(props.q, cursor, PREVIEW));
    const groups = paged((cursor) => api.groups(props.q, cursor, PREVIEW));
    const content = paged((cursor) => api.content(props.q, null, cursor));
    let hits: HTMLUListElement | undefined;
    const ask = () => Promise.all([people.more(), groups.more(), content.more()]);
    queueMicrotask(() => void ask());
    const settled = () => people.list() !== null && groups.list() !== null && content.list() !== null;
    const nothing = () => settled() && !people.list()!.items.length && !groups.list()!.items.length && !content.list()!.items.length;
    const failed = () => people.failed() ?? groups.failed() ?? content.failed();
    return (
        <div class="search-results" data-ui="search-everything" aria-busy={settled() || failed() ? undefined : 'true'}>
            <p class="visually-hidden" role="status" aria-live="polite" data-ui="search-status">
                {settled() ? (nothing() ? t('web.search.none', { query: props.q }) : t('web.search.found', { query: props.q })) : content.said()}
            </p>
            <Show when={nothing()}>
                <None q={props.q} />
            </Show>
            <Show when={people.list()?.items.length}>
                <section class="search-section" data-ui="search-section" data-kind="people" aria-labelledby="search-people">
                    <div class="search-section-head">
                        <h2 id="search-people">{tabWords('people')}</h2>
                        <Show when={people.list()?.next}>
                            <a href={searchPath(props.q, 'people')} data-ui="search-see-all" data-kind="people">
                                {t('web.search.see_all.people')}
                            </a>
                        </Show>
                    </div>
                    <PeopleRows rows={people.list()!.items} label={tabWords('people')} onGone={people.gone} />
                </section>
            </Show>
            <Show when={groups.list()?.items.length}>
                <section class="search-section" data-ui="search-section" data-kind="groups" aria-labelledby="search-groups">
                    <div class="search-section-head">
                        <h2 id="search-groups">{tabWords('groups')}</h2>
                        <Show when={groups.list()?.next}>
                            <a href={searchPath(props.q, 'groups')} data-ui="search-see-all" data-kind="groups">
                                {t('web.search.see_all.groups')}
                            </a>
                        </Show>
                    </div>
                    <GroupRows rows={groups.list()!.items} label={tabWords('groups')} />
                </section>
            </Show>
            <Show when={content.list()?.items.length}>
                <section class="search-section" data-ui="search-section" data-kind="content" aria-labelledby="search-content">
                    <div class="search-section-head">
                        <h2 id="search-content">{t('web.search.section.content')}</h2>
                    </div>
                    <Hits rows={content.list()!.items.map(hitRow)} words={words} label={t('web.search.section.content')} ref={(el) => (hits = el)} />
                    <More list={content.list()} loading={content.loading()} more={() => void content.more(hits, '[data-ui="search-hit"] a.search-hit-link')} />
                </section>
            </Show>
            <Show when={failed()}>
                {(e) => (
                    <Failed
                        error={e()}
                        retry={() => {
                            if (people.failed()) void people.more();
                            if (groups.failed()) void groups.more();
                            if (content.failed()) void content.more(hits, '[data-ui="search-hit"] a.search-hit-link');
                        }}
                    />
                )}
            </Show>
        </div>
    );
}

/** One kind's list, a page at a time. */
function Kind(props: { q: string; tab: Exclude<Tab, 'all'> }): JSX.Element {
    const words = wordsOf(props.q);
    const tab = props.tab;
    let root: HTMLElement | undefined;
    const label = tabWords(tab);
    const list =
        tab === 'people'
            ? paged((cursor) => api.people(props.q, cursor))
            : tab === 'groups'
              ? paged((cursor) => api.groups(props.q, cursor))
              : paged((cursor) => api.content(props.q, isContent(tab) ? tab : null, cursor));
    // Each kind's rows lead with their name's link; focus goes to the first a page more added.
    const first = tab === 'people' ? '[data-ui="person"] a.person-name' : tab === 'groups' ? '[data-ui="group-card"] a.name' : '[data-ui="search-hit"] a.search-hit-link';
    queueMicrotask(() => void list.more());
    return (
        <section class="search-results search-section" data-ui="search-kind" data-kind={tab} aria-label={label} aria-busy={list.list() || list.failed() ? undefined : 'true'} ref={(el: HTMLElement) => (root = el)}>
            <p class="visually-hidden" role="status" aria-live="polite" data-ui="search-status">
                {list.said() || (list.list() ? (list.list()!.items.length ? t('web.search.found', { query: props.q }) : t('web.search.none_here', { query: props.q })) : '')}
            </p>
            <Show when={list.list()}>
                {(l) => (
                    <Show when={l().items.length} fallback={<p class="muted" data-ui="search-none">{t('web.search.none_here', { query: props.q })}</p>}>
                        {tab === 'people' ? (
                            <PeopleRows rows={l().items as unknown as Row[]} label={label} onGone={list.gone} />
                        ) : tab === 'groups' ? (
                            <GroupRows rows={l().items as unknown as Group[]} label={label} />
                        ) : (
                            <Hits rows={(l().items as unknown as Hit[]).map(hitRow)} words={words} label={label} />
                        )}
                    </Show>
                )}
            </Show>
            <Show when={list.failed()}>{(e) => <Failed error={e()} retry={() => void list.more(root, first)} />}</Show>
            <More list={list.list()} loading={list.loading()} more={() => void list.more(root, first)} />
        </section>
    );
}

/** Nothing found anywhere: said, with what to try. */
function None(props: { q: string }): JSX.Element {
    return (
        <div class="search-none" data-ui="search-none">
            <p>{t('web.search.none', { query: props.q })}</p>
            <p class="muted">{t('web.search.none_hint')}</p>
        </div>
    );
}

/** Words with the searched ones marked. Text only: nothing here is markup. */
function Marked(props: { text: string; words: string[] }): JSX.Element {
    return <For each={marked(props.text, props.words)}>{(part) => (part.mark ? <mark>{part.text}</mark> : part.text)}</For>;
}

/** Found items: Archetype 4 48px horizontal search rows with 40x40 10px-rounded thumb, single-line title, snippet & meta. */
function Hits(props: { rows: HitRow[]; words: string[]; label: string; ref?: (el: HTMLUListElement) => void }): JSX.Element {
    return (
        <ul class="search-hits" aria-label={props.label} ref={props.ref}>
            <For each={props.rows}>
                {(r) => {
                    const lead = r.title || r.text;
                    return (
                        <li class="search-hit" data-ui="search-hit" data-id={r.id} data-kind={r.kind}>
                            <span class="search-hit-thumb u-media-well" aria-hidden="true">
                                <Show when={r.author?.avatar} fallback={<CardGlyph name={kindGlyph(r.kind)} size={18} />}>
                                    {(src) => <img src={`${src()}?size=thumb`} alt="" width="40" height="40" loading="lazy" />}
                                </Show>
                            </span>
                            <div class="search-hit-body">
                                <Show when={r.href} fallback={<span class="search-hit-link">{<Marked text={lead} words={props.words} />}</span>}>
                                    {(href) => (
                                        <a class={`search-hit-link${r.title ? ' title' : ' words'}`} href={href()}>
                                            <Marked text={lead} words={props.words} />
                                        </a>
                                    )}
                                </Show>
                                <Show when={r.title && r.text}>
                                    <p class="search-hit-text">
                                        <Marked text={r.text} words={props.words} />
                                    </p>
                                </Show>
                                <div class="search-hit-meta" data-vt-row>
                                    <span class="u-pill search-hit-kind">{kindName(r.kind)}</span>
                                    <Show when={r.author} fallback={<span>{t('web.item.anonymous')}</span>}>
                                        {(a) => (
                                            <a class="search-hit-author" href={profilePath(a())}>
                                                {a().display_name}
                                            </a>
                                        )}
                                    </Show>
                                    <Show when={r.at}>
                                        <span aria-hidden="true">·</span>
                                        <When at={r.at} />
                                    </Show>
                                </div>
                            </div>
                        </li>
                    );
                }}
            </For>
        </ul>
    );
}
