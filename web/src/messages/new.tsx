/**
 * A new conversation, `/messages/new` (docs/web-member-messenger.md,
 * "Starting a conversation"): a "To" field that finds people (two
 * characters, `/search/profiles`), each chosen a chip; with two or more a
 * name for the group; and the composer. Nothing is made until the first
 * message is sent (`startConversation` with it), and the address is then
 * replaced by the conversation's. `?to={profile}` comes from a profile's
 * Message: when the two already have a direct conversation, the app goes
 * there instead (`findDirectConversation`, which makes nothing).
 */
import { createSignal, createUniqueId, For, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, Problem, type Me, type Profile } from '../app/api';
import { t } from '../app/i18n';
import { problemText } from '../app/problems';
import { navigate } from '../app/router';
import { useTitle } from '../frame/title';
import * as api from './api';
import { newKey } from './api';
import { startBody } from './model';
import { Face } from './parts';
import { conversationPath, inboxPath } from './routes';
import { Writer } from './writer';

export function NewConversation(props: { to: string[]; me: Me }): JSX.Element {
    useTitle(() => t('web.messages.new'));
    const id = createUniqueId();
    const [chosen, setChosen] = createSignal<Profile[]>([]);
    const [query, setQuery] = createSignal('');
    const [found, setFound] = createSignal<Profile[]>([]);
    const [active, setActive] = createSignal(0);
    const [title, setTitle] = createSignal('');
    const [error, setError] = createSignal<unknown>(null);
    const [looking, setLooking] = createSignal(props.to.length > 0);
    let asked = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    onCleanup(() => clearTimeout(timer));
    const me = () => props.me.active_profile_id;
    /** The key the first message is sent with, kept across Try again. */
    let key = newKey();

    // The people the address names; one with whom a direct conversation exists goes to it.
    void (async () => {
        const wanted = props.to.filter((p) => p !== me());
        if (wanted.length === 1) {
            try {
                const c = await api.direct(wanted[0]!);
                navigate(conversationPath(c.id), { replace: true });
                return;
            } catch (e) {
                if (!(e instanceof Problem && e.status === 404)) setError(e);
            }
        }
        const people = await Promise.all(wanted.map((p) => get<Profile>(`/profiles/${encodeURIComponent(p)}`).catch(() => null)));
        setChosen(people.filter((p): p is Profile => !!p));
        setLooking(false);
    })();

    const look = (q: string) => {
        setQuery(q);
        clearTimeout(timer);
        const mine = ++asked;
        if (q.trim().length < 2) {
            setFound([]);
            return;
        }
        timer = setTimeout(() => {
            api.people(q.trim()).then(
                (list) => {
                    if (mine !== asked) return;
                    const taken = new Set([...chosen().map((p) => p.id), me()]);
                    setFound(list.filter((p) => !taken.has(p.id) && p.kind !== 'group'));
                    setActive(0);
                },
                () => mine === asked && setFound([]),
            );
        }, 200);
    };
    const choose = (p: Profile) => {
        setChosen([...chosen(), p]);
        setFound([]);
        setQuery('');
        asked++;
        document.getElementById(`${id}-to`)?.focus();
    };
    const unchoose = (p: Profile) => {
        setChosen(chosen().filter((x) => x.id !== p.id));
        document.getElementById(`${id}-to`)?.focus();
    };
    const keydown = (e: KeyboardEvent) => {
        if (!found().length) {
            if (e.key === 'Backspace' && !query() && chosen().length) unchoose(chosen()[chosen().length - 1]!);
            return;
        }
        if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
            e.preventDefault();
            setActive((active() + (e.key === 'ArrowDown' ? 1 : found().length - 1)) % found().length);
        } else if (e.key === 'Enter') {
            e.preventDefault();
            choose(found()[active()]!);
        } else if (e.key === 'Escape') {
            setFound([]);
        }
    };

    const send = async (html: string, media: { id: string }[]): Promise<boolean> => {
        if (!chosen().length) {
            setError(t('web.messages.to_required'));
            document.getElementById(`${id}-to`)?.focus();
            return false;
        }
        setError(null);
        try {
            const c = await api.start(
                startBody(
                    chosen().map((p) => p.id),
                    title(),
                    html,
                    media.map((m) => m.id),
                ),
                key,
            );
            navigate(conversationPath(c.id), { replace: true });
            return true;
        } catch (e) {
            // Refused, the next press is another intent; lost, the same one again.
            if (!(e instanceof Problem && (e.code === 'network' || e.status >= 500))) key = newKey();
            setError(e);
            return false;
        }
    };

    return (
        <div class="thread new-conversation" data-ui="new-conversation" aria-busy={looking() ? 'true' : undefined}>
            <header class="thread-head">
                <a class="msg-tool thread-back" href={inboxPath()} aria-label={t('web.messages.back')}>
                    <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
                        <path d="m15 18-6-6 6-6" />
                    </svg>
                </a>
                <h1>{t('web.messages.new')}</h1>
            </header>
            <div class="new-fields">
                <div class="new-to">
                    <label class="ui-label" for={`${id}-to`}>
                        {t('web.messages.to')}
                    </label>
                    <div class="new-chips">
                        <For each={chosen()}>
                            {(p) => (
                                <span class="chip new-chip" data-ui="new-chip" data-id={p.id}>
                                    <Face p={p} size="small" />
                                    {p.display_name}
                                    <button type="button" class="msg-tool" aria-label={t('web.messages.to_remove', { name: p.display_name })} onClick={() => unchoose(p)}>
                                        ×
                                    </button>
                                </span>
                            )}
                        </For>
                        <input
                            id={`${id}-to`}
                            class="ui-input"
                            data-ui="new-to"
                            autocomplete="off"
                            role="combobox"
                            aria-expanded={found().length ? 'true' : 'false'}
                            aria-controls={`${id}-found`}
                            aria-activedescendant={found().length ? `${id}-found-${active()}` : undefined}
                            placeholder={t('web.messages.to_placeholder')}
                            value={query()}
                            onInput={(e) => look(e.currentTarget.value)}
                            onKeyDown={keydown}
                        />
                    </div>
                    <Show when={found().length}>
                        <ul class="new-found" id={`${id}-found`} role="listbox" aria-label={t('web.messages.to')} data-ui="new-found">
                            <For each={found()}>
                                {(p, i) => (
                                    <li id={`${id}-found-${i()}`} role="option" aria-selected={active() === i() ? 'true' : 'false'} data-id={p.id} onMouseDown={(e) => e.preventDefault()} onClick={() => choose(p)}>
                                        <Face p={p} size="small" />
                                        <span>{p.display_name}</span>
                                        <Show when={p.handle}>
                                            <small class="muted">@{p.handle}</small>
                                        </Show>
                                    </li>
                                )}
                            </For>
                        </ul>
                    </Show>
                </div>
                <Show when={chosen().length > 1}>
                    <div class="ui-field">
                        <label class="ui-label" for={`${id}-name`}>
                            {t('web.messages.group_name')}
                        </label>
                        <input id={`${id}-name`} class="ui-input" data-ui="new-name" maxlength="100" value={title()} onInput={(e) => setTitle(e.currentTarget.value)} />
                    </div>
                </Show>
                <Show when={error()}>
                    {(e) => (
                        <p class="form-error" role="alert" data-ui="new-error">
                            {typeof e() === 'string' ? (e() as string) : problemText(e())}
                        </p>
                    )}
                </Show>
            </div>
            <div class="new-spacer" />
            <Writer label={t('web.messages.first_label')} placeholder={t('web.messages.first')} slot="message-new" me={props.me} refusal={null} send={(html, media) => send(html, media)} />
        </div>
    );
}
