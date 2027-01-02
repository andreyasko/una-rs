/**
 * What was posted in a group, by kind (docs/web-member-groups.md, "The
 * group's content"): posts, discussions, events, photos, videos, files and
 * albums, each its own route with `context` (`GET /posts?context=`), a
 * keyset page at a time, and each kind an address of its own
 * (`?kind=events`). A row is the item's title, who posted it and when, as a
 * link to its page.
 *
 * `GET /groups/{id}/content` answers only ids and kinds, so a page of it
 * would cost a request per row; the kinds' own lists answer whole items, a
 * page in one request, and only what the viewer may see.
 *
 * A member who may post here has the kind's form a click away, already in the
 * group: the same form as the kind's own list opens, with `?context_id=`.
 */
import { createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { problemText } from '../app/problems';
import { profileHref } from '../blocks/parts';
import * as api from './api';
import { sectionPath } from './routes';
import { dateWords } from './header';
import { addPage, CONTENT_KINDS, contentRow, type ContentKind, type ContentRow, type Group, type Paged } from './model';
import { Busy } from '../ui/wait';

/** Each kind's way in, in the words of its list's own header action; the form starts in this group (`?context_id=`). */
const ADD_WORDS: Record<ContentKind, string> = {
    posts: 'menu.new_post',
    discussions: 'menu.new_discussion',
    events: 'page.new_event',
    photos: 'menu.new_photos',
    videos: 'menu.new_video',
    files: 'menu.new_file',
    albums: 'menu.new_album',
};

export function Content(props: { group: Group; kind: string | undefined }): JSX.Element {
    const kind = (): ContentKind => ((CONTENT_KINDS as readonly string[]).includes(props.kind ?? '') ? (props.kind as ContentKind) : 'posts');
    return (
        <section class="group-section" data-ui="group-content" data-kind={kind()}>
            <h2 class="visually-hidden">{t('web.groups.section.content')}</h2>
            <nav class="u-tabs group-tabs" data-variant="capsule" aria-label={t('web.groups.content.kinds')} data-ui="group-content-kinds" data-vt-nav data-vt-indicator="none">
                <For each={CONTENT_KINDS}>
                    {(k) => (
                        <a class="u-tab" href={`${sectionPath(props.group.id, 'content')}${k === 'posts' ? '' : `?kind=${k}`}`} data-kind={k} aria-current={k === kind() ? 'page' : undefined}>
                            <span>{t(`web.groups.content.${k}`)}</span>
                        </a>
                    )}
                </For>
            </nav>
            <Show when={props.group.viewer?.can_post}>
                <div class="group-content-add">
                    <a class="button small" href={`/${kind()}/new?context_id=${props.group.id}`} data-ui="group-content-add" data-kind={kind()}>
                        {t(ADD_WORDS[kind()])}
                    </a>
                </div>
            </Show>
            <Show when={kind()} keyed>
                {(k) => <Rows group={props.group} kind={k} />}
            </Show>
        </section>
    );
}

function Rows(props: { group: Group; kind: ContentKind }): JSX.Element {
    const [list, setList] = createSignal<Paged<ContentRow> | null>(null);
    const [failed, setFailed] = createSignal<unknown>(null);
    const [loading, setLoading] = createSignal(false);
    const [said, setSaid] = createSignal('');
    let root: HTMLUListElement | undefined;
    async function more(first = false) {
        if (loading()) return;
        setLoading(true);
        setFailed(null);
        try {
            const page = await api.content(props.kind, props.group.id, first ? null : (list()?.next ?? null));
            const before = list()?.items.length ?? 0;
            const rows = { items: page.items.map((i) => contentRow(props.kind, i)), next_cursor: page.next_cursor };
            setList(addPage(first ? { items: [], next: null } : (list() ?? { items: [], next: null }), rows, (r) => r.id));
            if (!first) {
                setSaid(t('web.groups.members.loaded', { count: rows.items.length }));
                queueMicrotask(() => root?.querySelectorAll<HTMLElement>('[data-ui="group-content-row"] a.title')[before]?.focus());
            }
        } catch (e) {
            setFailed(e);
        } finally {
            setLoading(false);
        }
    }
    queueMicrotask(() => void more(true));
    return (
        <div>
            <p class="visually-hidden" role="status" aria-live="polite">
                {said()}
            </p>
            <Show when={list()} fallback={<Show when={!failed()}><p class="muted" aria-busy="true"><Busy>{t('web.feed.loading')}</Busy></p></Show>}>
                {(l) => (
                    <Show when={l().items.length} fallback={<p class="muted" data-ui="group-content-empty">{t('web.groups.content.empty')}</p>}>
                        <ul class="group-rows" ref={(el) => (root = el)}>
                            <For each={l().items}>
                                {(r) => (
                                    <li data-ui="group-content-row" data-id={r.id} data-kind={r.kind}>
                                        <a class="title" href={r.href}>
                                            {r.title || t('web.groups.content.untitled')}
                                        </a>
                                        <span class="muted small">
                                            <Show when={r.author} fallback={t('web.item.anonymous')}>
                                                {(a) => <a href={profileHref(a())}>{a().display_name}</a>}
                                            </Show>
                                            <Show when={r.at}>
                                                {(at) => (
                                                    <>
                                                        {' · '}
                                                        <time datetime={at()}>{dateWords(at(), r.zone)}</time>
                                                    </>
                                                )}
                                            </Show>
                                        </span>
                                    </li>
                                )}
                            </For>
                        </ul>
                    </Show>
                )}
            </Show>
            <Show when={failed()}>
                <p class="form-error" role="alert" data-ui="group-content-error">
                    {problemText(failed())}
                </p>
            </Show>
            <Show when={list()?.next || failed()}>
                <div class="feed-more">
                    <button type="button" class="button" data-ui="group-content-more" aria-disabled={loading() ? 'true' : undefined} onClick={() => void more(list() === null)}>
                        {loading() ? <Busy>{t('web.feed.loading')}</Busy> : failed() ? t('web.retry') : t('web.groups.more')}
                    </button>
                </div>
            </Show>
        </div>
    );
}
