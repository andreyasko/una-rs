/**
 * Settings > Blocked and muted (docs/web-member-settings.md, "Sections in
 * detail", variant 6 A): the acting profile's three short lists on one page,
 * Blocked (`/me/blocks`), Muted (`/me/mutes`) and Hidden from People
 * (`/me/dismissed`), each newest first, a page at a time with Show more,
 * each saying in a line what it does. Unblock, Unmute and Show in People are
 * done at once; the row stays, said as done, with Undo, until the page is
 * left. A lazy chunk.
 */
import { createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Me } from '../app/api';
import { profilePath } from '../app/embedded';
import { t } from '../app/i18n';
import { problemText } from '../app/problems';
import { send } from '../app/send';
import { activeProfile } from '../app/session';
import { Avatar } from '../frame/frame';
import { When } from '../member/parts';
import { loadPeople, type Connected, type PeopleList } from './api';
import { Failed } from './parts';
import { Wait } from '../ui/wait';

/** Each list's route to undo a row at, and to do it again (`/profiles/{id}/<path>`). */
const UNDO: Record<PeopleList, string> = { blocks: 'block', mutes: 'mute', dismissed: 'dismiss' };
const LISTS: PeopleList[] = ['blocks', 'mutes', 'dismissed'];

export function BlockedSection(props: { me: Me }): JSX.Element {
    return (
        <Show when={activeProfile(props.me)?.id} keyed>
            {(id) => (
                <div class="settings-body" data-ui="settings-blocked" data-profile={id}>
                    <For each={LISTS}>{(list) => <People list={list} />}</For>
                </div>
            )}
        </Show>
    );
}

type Row = Connected & { undone: boolean };

function People(props: { list: PeopleList }): JSX.Element {
    const [rows, setRows] = createSignal<Row[] | null>(null);
    const [next, setNext] = createSignal<string | null>(null);
    const [failure, setFailure] = createSignal<unknown>(null);
    const [busy, setBusy] = createSignal<string | null>(null);
    const [error, setError] = createSignal('');
    const [said, setSaid] = createSignal('');
    const heading = `people-${props.list}-heading`;
    const more = (cursor: string | null) => {
        setFailure(null);
        return loadPeople(props.list, cursor).then(
            (page) => {
                // A row already shown (one undone and done again meanwhile) isn't listed twice.
                const shown = new Set((rows() ?? []).map((r) => r.profile.id));
                setRows([...(rows() ?? []), ...page.items.filter((c) => !shown.has(c.profile.id)).map((c) => ({ ...c, undone: false }))]);
                setNext(page.next_cursor);
            },
            setFailure,
        );
    };
    queueMicrotask(() => void more(null));
    const press = async (row: Row) => {
        if (busy()) return;
        const undo = !row.undone;
        setBusy(row.profile.id);
        setError('');
        try {
            await send(undo ? 'DELETE' : 'POST', `/profiles/${encodeURIComponent(row.profile.id)}/${UNDO[props.list]}`);
            setRows((rows() ?? []).map((r) => (r.profile.id === row.profile.id ? { ...r, undone: undo } : r)));
            setSaid(t(`web.settings.people.${props.list}.${undo ? 'undone' : 'again'}`, { name: row.profile.display_name }));
            // The row's button changed its words: focus stays on it.
            queueMicrotask(() => document.querySelector<HTMLElement>(`[data-ui="people-row"][data-list="${props.list}"][data-profile="${CSS.escape(row.profile.id)}"] button`)?.focus());
        } catch (e) {
            setError(problemText(e));
        } finally {
            setBusy(null);
        }
    };
    return (
        <section class="card" aria-labelledby={heading} data-ui="people-list" data-list={props.list}>
            <h2 id={heading}>{t(`web.settings.people.${props.list}`)}</h2>
            <p class="muted small">{t(`web.settings.people.${props.list}.about`)}</p>
            <p class="visually-hidden" role="status" data-ui="people-said">
                {said()}
            </p>
            <Show when={error()}>
                <p class="form-error" role="alert" data-ui="form-error">
                    {error()}
                </p>
            </Show>
            <Show when={rows()} fallback={<Show when={failure()} fallback={<Wait part />}>{(f) => <Failed error={f()} retry={() => more(null)} />}</Show>}>
                {(list) => (
                    <Show when={list().length} fallback={<p class="muted" data-ui="people-none">{t(`web.settings.people.${props.list}.none`)}</p>}>
                        <ul class="rows settings-rows">
                            <For each={list()} keyed={(r) => r.profile.id}>
                                {(r) => (
                                    <li class="settings-row" data-ui="people-row" data-list={props.list} data-profile={r().profile.id} data-undone={r().undone ? 'true' : 'false'}>
                                        <div class="settings-row-head settings-person">
                                            <Avatar name={r().profile.display_name} src={r().profile.avatar} />
                                            <div class="grow">
                                                <a href={profilePath(r().profile)} class="settings-person-name">
                                                    {r().profile.display_name}
                                                </a>
                                                <p class="muted small">
                                                    <Show when={r().undone} fallback={<>{t(`web.settings.people.${props.list}.since`)} <When at={r().since} /></>}>
                                                        <span data-ui="people-done">{t(`web.settings.people.${props.list}.done`)}</span>
                                                    </Show>
                                                </p>
                                            </div>
                                            <button
                                                type="button"
                                                class="button small"
                                                data-ui="people-action"
                                                aria-label={t(`web.settings.people.${props.list}.${r().undone ? 'redo' : 'undo'}_named`, { name: r().profile.display_name })}
                                                aria-disabled={busy() ? 'true' : undefined}
                                                onClick={() => void press(r())}
                                            >
                                                {r().undone ? t('web.settings.people.undo') : t(`web.settings.people.${props.list}.undo`)}
                                            </button>
                                        </div>
                                    </li>
                                )}
                            </For>
                        </ul>
                        <Show when={next()}>
                            {(cursor) => (
                                <button type="button" class="button small" data-ui="people-more" onClick={() => void more(cursor())}>
                                    {t('web.settings.people.more')}
                                </button>
                            )}
                        </Show>
                    </Show>
                )}
            </Show>
        </section>
    );
}
