/**
 * People, for a signed-in member (docs/web-member-profiles.md, "People"):
 * the layout's `identity.people` block, the site's profiles newest first
 * (or its featured ones), with a search above it in the main column.
 *
 * - The list starts from the block's first page, which came with the page,
 *   and pages by the block's own endpoint and its cursor with a button;
 *   `GET /people` may answer a page with fewer rows, or none, and still a
 *   cursor, so the button stays until the cursor is gone.
 * - The search asks `GET /search/profiles?q=` 300 ms after the last
 *   keystroke (two characters at least) and shows what it found in place
 *   of the list, saying how many in a polite live region; emptied, the list
 *   is back as it was. An answer to an older query is dropped.
 * - Each row has the actions una-rs says it offers (`profile_row`); one
 *   dismissed leaves the list and the search's results.
 *
 * A lazy chunk, loaded where the page has the block.
 */
import { createSignal, createUniqueId, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../app/api';
import { t } from '../app/i18n';
import { problemText } from '../app/problems';
import { olderPath } from '../member/model';
import * as api from './api';
import { PeopleList } from './people-list';
import './profiles.css';
import { Busy } from '../ui/wait';

type Page = { items: api.ProfileRow[]; next_cursor: string | null };

export function People(props: { title: string; endpoint: string | null; data: Page; search: boolean; compact?: boolean; design?: Schemas['BlockDesign'] | null }): JSX.Element {
    const [items, setItems] = createSignal<api.ProfileRow[]>(props.data.items);
    const [next, setNext] = createSignal<string | null>(props.data.next_cursor);
    const [loading, setLoading] = createSignal(false);
    const [failed, setFailed] = createSignal<unknown>(null);
    const [query, setQuery] = createSignal('');
    const [found, setFound] = createSignal<api.ProfileRow[] | null>(null);
    const [said, setSaid] = createSignal('');
    const field = createUniqueId();
    let list: HTMLDivElement | undefined;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let asked = 0;
    onCleanup(() => clearTimeout(timer));

    const more = async () => {
        const cursor = next();
        const path = cursor && props.endpoint ? olderPath(props.endpoint, cursor) : null;
        if (!path || loading()) return;
        setLoading(true);
        setFailed(null);
        try {
            const page = await get<Page>(path);
            const seen = new Set(items().map((p) => p.id));
            const added = page.items.filter((p) => !seen.has(p.id));
            setItems([...items(), ...added]);
            setNext(page.next_cursor);
            setSaid(t('web.profile.list.loaded', { count: added.length }));
            const first = added[0];
            if (first) queueMicrotask(() => requestAnimationFrame(() => list?.querySelector<HTMLElement>(`[data-id="${CSS.escape(first.id)}"] a.name, [data-id="${CSS.escape(first.id)}"] a`)?.focus()));
        } catch (e) {
            setFailed(e);
        } finally {
            setLoading(false);
        }
    };

    const view = (p: api.ProfileRow) => ({ profile: p, actions: p.actions });
    const gone = (p: api.ProfileRow) => {
        setItems(items().filter((x) => x.id !== p.id));
        setFound((f) => f && f.filter((x) => x.id !== p.id));
    };

    const typed = (value: string) => {
        setQuery(value);
        clearTimeout(timer);
        const q = value.trim();
        const mine = ++asked;
        if (q.length < 2) {
            setFound(null);
            setSaid('');
            return;
        }
        timer = setTimeout(() => {
            api.search(q).then(
                (people) => {
                    if (mine !== asked) return;
                    setFound(people);
                    setSaid(t('web.people.found', { count: people.length }));
                },
                (e: unknown) => mine === asked && setFailed(e),
            );
        }, 300);
    };

    // As blocks/parts.tsx's Frame: with no card in the main column unless its frame has one, and in a side column a card unless it has none.
    const surface = () => {
        const [bg, off] = [props.design?.frame?.bg, props.design?.bg_hidden_on?.includes('desktop') === true];
        return bg !== true && (!props.compact || bg === false || off) ? 'canvas' : undefined;
    };
    const hideTitle = () => props.design?.frame?.title === false || props.design?.title_hidden_on?.includes('desktop') === true;

    return (
        <section class="block block-people" data-kind="identity.people" data-surface={surface()} data-compact={props.compact ? 'true' : undefined}>
            <Show when={props.title && !hideTitle()}>
                <Show when={props.design?.more_path} fallback={<h2 class="block-title">{props.title}</h2>}>
                    {(more) => (
                        <div class="block-head">
                            <h2 class="block-title">{props.title}</h2>
                            <a class="block-more" href={more()}>
                                {t('web.block.see_all')}
                            </a>
                        </div>
                    )}
                </Show>
            </Show>
            <div class="people-page" data-ui="people" ref={(el: HTMLDivElement) => (list = el)}>
                <Show when={props.search && !props.compact}>
                    {/* As the other browsers' (groups, messages): the field says what it finds, its label is for screen readers. */}
                    <div class="people-search" role="search">
                        <label class="visually-hidden" for={field}>
                            {t('web.people.search')}
                        </label>
                        <input class="ui-input" id={field} type="search" autocomplete="off" data-ui="people-search" placeholder={t('web.people.search')} value={query()} onInput={(e) => typed(e.currentTarget.value)} />
                    </div>
                </Show>
                <p class="visually-hidden" role="status" aria-live="polite" data-ui="people-status">
                    {said()}
                </p>
                <Show when={failed()}>
                    <p class="form-error" role="alert">
                        {problemText(failed())}
                    </p>
                </Show>
                <Show
                    when={found()}
                    fallback={
                        <>
                            <Show when={items().length} fallback={<p class="block-empty muted">{t('web.feed.empty')}</p>}>
                                <PeopleList rows={items()} view={view} compact={props.compact} onGone={gone} />
                            </Show>
                            <Show when={next()}>
                                <div class="feed-more">
                                    <button type="button" class="button" data-ui="people-more" aria-disabled={loading() ? 'true' : undefined} onClick={() => void more()}>
                                        {loading() ? <Busy>{t('web.feed.loading')}</Busy> : t('web.profile.list.more')}
                                    </button>
                                </div>
                            </Show>
                        </>
                    }
                >
                    {(people) => (
                        <Show when={people().length} fallback={<p class="muted" data-ui="people-none">{t('web.people.none', { query: query().trim() })}</p>}>
                            <PeopleList rows={people()} view={view} compact={props.compact} onGone={gone} label={t('web.people.results')} />
                        </Show>
                    )}
                </Show>
            </div>
        </section>
    );
}
