/**
 * A conversation's details, `/messages/{id}/details`
 * (docs/web-member-messenger.md, "Details"): a pane beside the conversation
 * on wide screens, a sheet over it on narrow ones; Back and its close link
 * leave it. Three tabs, each an address of its own:
 *
 * - **About** (`/details`): a group's name, which its owner renames in
 *   place; Mute and Star; the members a page at a time
 *   (`listConversationMembers`) with each one's role, where a group's owner
 *   adds people (the picker of a new conversation) and takes them out, and a
 *   talk says its members are its group's or its event's, with a link there;
 *   Clear history for me and Leave (a group), Leave chat (a talk) or Hide (a
 *   direct conversation), each after a question.
 * - **Search** (`?tab=search&q=`): the conversation's messages with the
 *   words, newest first, each opening history at it.
 * - **Saved** (`?tab=saved`): the viewer's saved messages of it, each
 *   opening history at it, with Unsave.
 *
 * A hit opened beside the pane keeps the pane (`/details…#message-{id}`); a
 * sheet gives way to the conversation (`/messages/{id}#message-{id}`).
 */
import { createEffect, createSignal, createUniqueId, For, Match, onCleanup, onSettled, Show, Switch } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Me, Profile, Schemas } from '../app/api';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { navigate } from '../app/router';
import { Prompt } from '../ui/dialog';
import { PersonRow } from '../rows/person-row';
import * as api from './api';
import { FoundList, FoundRow, savedList, searchList, Unsave } from './found';
import { can, me as account, standingOf } from '../app/session';
import { detailsMay, type Conversation, type Message } from './model';
import { PeoplePicker } from './people';
import { nameOf, profilePath } from './parts';
import { conversationPath, DETAILS_TABS, detailsPath, inboxPath, type DetailsTab } from './routes';
import { dropRow } from './store';

type Member = Schemas['ConversationMember'];

export function Details(props: { c: Conversation; me: Me; tab: DetailsTab; q: string; onChanged: (c: Conversation) => void }): JSX.Element {
    let pane: HTMLElement | undefined;
    const me = () => props.me.active_profile_id;
    /** Opens history at a message: beside the pane when it is one, else in place of the sheet. */
    const open = (m: Message) => (e: MouseEvent) => {
        if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
        const sheet = !!pane && getComputedStyle(pane).position === 'absolute';
        e.preventDefault();
        navigate(sheet ? conversationPath(props.c.id, m.id) : detailsPath(props.c.id, props.tab, props.q, m.id), { scroll: false });
    };
    return (
        <aside class="thread-details" data-ui="thread-details-pane" data-tab={props.tab} aria-labelledby="details-heading" ref={(el: HTMLElement) => (pane = el)}>
            <div class="details-head">
                <h2 id="details-heading">{t('web.messages.details')}</h2>
                <a class="button ghost icon" href={conversationPath(props.c.id)} aria-label={t('web.close')} data-ui="details-close">
                    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
                        <path d="M18 6 6 18M6 6l12 12" />
                    </svg>
                </a>
            </div>
            <nav class="details-tabs" aria-label={t('web.messages.details')} data-ui="details-tabs">
                <For each={DETAILS_TABS}>
                    {(tab) => (
                        <a class="button chip inbox-filter" href={detailsPath(props.c.id, tab)} data-tab={tab} aria-current={props.tab === tab ? 'page' : undefined}>
                            {t(`web.messages.tab.${tab}`)}
                        </a>
                    )}
                </For>
            </nav>
            <Switch>
                <Match when={props.tab === 'search'}>
                    <Search c={props.c} me={me()} q={props.q} open={open} />
                </Match>
                <Match when={props.tab === 'saved'}>
                    <SavedHere c={props.c} me={me()} open={open} />
                </Match>
                <Match when={true}>
                    <About c={props.c} me={props.me} onChanged={props.onChanged} />
                </Match>
            </Switch>
        </aside>
    );
}

// ---------- About ----------

function About(props: { c: Conversation; me: Me; onChanged: (c: Conversation) => void }): JSX.Element {
    const id = createUniqueId();
    const me = () => props.me.active_profile_id;
    const may = () => detailsMay(props.c, !!standingOf(account()) && !can('messages.start'));
    const [members, setMembers] = createSignal<Member[]>([]);
    const [cursor, setCursor] = createSignal<string | null>(null);
    const [failed, setFailed] = createSignal<unknown>(null);
    // The list and what follows it draw once the first page has come (or failed), so Clear and Leave
    // don't move down under the pointer as the members come in.
    const [loaded, setLoaded] = createSignal(false);
    const [adding, setAdding] = createSignal(false);
    const [asking, setAsking] = createSignal<{ kind: 'clear' | 'leave' } | { kind: 'remove'; who: Profile } | null>(null);
    let round = 0;
    const load = (from: string | null) => {
        const mine = from ? round : ++round;
        return api.members(props.c.id, from).then(
            (page) => {
                if (mine !== round) return;
                setMembers([...(from ? members() : []), ...page.items]);
                setCursor(page.next_cursor ?? null);
                setFailed(null);
                setLoaded(true);
            },
            (e: unknown) => {
                if (mine !== round) return;
                setFailed(e);
                setLoaded(true);
            },
        );
    };
    // The members again when their count changes: someone added or gone, here or by the stream.
    let counted = -1;
    createEffect(
        () => props.c.member_count,
        (n) => {
            if (n === counted) return;
            counted = n;
            void load(null);
        },
    );
    const toggle = async (what: 'muted' | 'starred') => {
        const before = props.c;
        const on = !before.viewer[what];
        props.onChanged({ ...before, viewer: { ...before.viewer, [what]: on } });
        try {
            props.onChanged(await api.update(before.id, { [what]: on }));
        } catch (e) {
            props.onChanged(before);
            notify({ title: problemText(e), kind: 'error' });
        }
    };

    // ---------- Rename ----------
    const [title, setTitle] = createSignal(props.c.title ?? '');
    const [renaming, setRenaming] = createSignal(false);
    const [renameError, setRenameError] = createSignal<unknown>(null);
    const rename = async (e: SubmitEvent) => {
        e.preventDefault();
        if (renaming()) return;
        const next = title().trim();
        if (next === (props.c.title ?? '')) return;
        setRenaming(true);
        setRenameError(null);
        try {
            const c = await api.update(props.c.id, { title: next || null });
            props.onChanged(c);
            setTitle(c.title ?? '');
            notify({ title: t('web.messages.renamed'), kind: 'success' });
        } catch (x) {
            setRenameError(x);
        } finally {
            setRenaming(false);
        }
    };

    // ---------- Add people ----------
    const [chosen, setChosen] = createSignal<Profile[]>([]);
    const [addError, setAddError] = createSignal<unknown>(null);
    const [busy, setBusy] = createSignal(false);
    const add = async (e: SubmitEvent) => {
        e.preventDefault();
        if (busy() || !chosen().length) return;
        setBusy(true);
        setAddError(null);
        try {
            const c = await api.addMembers(
                props.c.id,
                chosen().map((p) => p.id),
            );
            notify({ title: t('web.messages.added', { count: chosen().length }), kind: 'success' });
            setChosen([]);
            setAdding(false);
            props.onChanged(c);
            document.querySelector<HTMLElement>('[data-ui="details-add"]')?.focus();
        } catch (x) {
            setAddError(x);
        } finally {
            setBusy(false);
        }
    };

    // ---------- Questions ----------
    const ask = (): { title: string; text: string; yes: string; run: () => Promise<void> } | null => {
        const a = asking();
        if (!a) return null;
        if (a.kind === 'clear')
            return {
                title: t('web.messages.clear_title'),
                text: t('web.messages.clear_text'),
                yes: t('web.messages.clear'),
                run: async () => {
                    props.onChanged(await api.clear(props.c.id));
                    notify({ title: t('web.messages.cleared'), kind: 'success' });
                },
            };
        if (a.kind === 'remove')
            return {
                title: t('web.messages.remove_title', { name: a.who.display_name }),
                text: t('web.messages.remove_text'),
                yes: t('web.messages.remove'),
                run: async () => {
                    await api.removeMember(props.c.id, a.who.id);
                    setMembers(members().filter((m) => m.profile.id !== a.who.id));
                    props.onChanged(await api.conversation(props.c.id));
                },
            };
        const leave = may().leave;
        return {
            title: t(`web.messages.${leave}_title`),
            text: t(`web.messages.${leave}_text`),
            yes: t(`web.messages.${leave}`),
            run: async () => {
                await api.leave(props.c.id);
                dropRow(props.c.id);
                notify({ title: t(`web.messages.${leave}_done`), kind: 'success' });
                navigate(inboxPath(), { replace: true });
            },
        };
    };

    const skip = () => new Set([me() ?? '', ...members().map((m) => m.profile.id), ...props.c.members.map((p) => p.id)]);
    return (
        <div class="details-about" data-ui="details-about">
            <Show when={may().rename} fallback={<Show when={props.c.title}>{(name) => <p class="details-name" data-ui="details-name">{name()}</p>}</Show>}>
                <form class="details-rename" data-ui="details-rename" onSubmit={rename}>
                    <label class="ui-label" for={`${id}-name`}>
                        {t('web.messages.name')}
                    </label>
                    <div class="details-row">
                        <input id={`${id}-name`} class="ui-input" data-ui="details-name-field" maxlength="100" placeholder={nameOf({ ...props.c, title: null }, me())} value={title()} onInput={(e) => setTitle(e.currentTarget.value)} />
                        <button type="submit" class="button small" data-ui="details-rename-save" aria-disabled={renaming() ? 'true' : undefined}>
                            {t('web.messages.rename')}
                        </button>
                    </div>
                    <Show when={renameError()}>
                        <p class="field-error" role="alert">
                            {problemText(renameError())}
                        </p>
                    </Show>
                </form>
            </Show>
            <div class="details-switches">
                <label class="ui-switch-row">
                    <span class="ui-switch-label">{t('web.messages.mute')}</span>
                    <input type="checkbox" role="switch" class="ui-switch" data-ui="details-mute" checked={props.c.viewer.muted} onChange={() => void toggle('muted')} />
                </label>
                <label class="ui-switch-row">
                    <span class="ui-switch-label">{t('web.messages.star')}</span>
                    <input type="checkbox" role="switch" class="ui-switch" data-ui="details-star" checked={props.c.viewer.starred} onChange={() => void toggle('starred')} />
                </label>
            </div>
            <div class="details-row">
                <h3 data-ui="details-count">{t('web.messages.members', { count: props.c.member_count })}</h3>
                <Show when={may().add && !adding()}>
                    <button type="button" class="button small" data-ui="details-add" onClick={() => setAdding(true)}>
                        {t('web.messages.add_people')}
                    </button>
                </Show>
            </div>
            <Show when={props.c.context}>
                {(x) => (
                    <p class="muted" data-ui="details-context">
                        <a href={x().kind === 'group' ? `/groups/${x().id}` : `/events/${x().id}`}>{t(x().kind === 'group' ? 'web.messages.members_of_group' : 'web.messages.members_of_event')}</a>
                    </p>
                )}
            </Show>
            <Show when={adding()}>
                <form class="details-adding stack" data-ui="details-adding" onSubmit={add}>
                    <PeoplePicker id={`${id}-add`} label={t('web.messages.add_who')} chosen={chosen()} onChange={setChosen} skip={skip} />
                    <Show when={addError()}>
                        <p class="form-error" role="alert" data-ui="details-add-error">
                            {problemText(addError())}
                        </p>
                    </Show>
                    <div class="actions">
                        <button
                            type="button"
                            class="button small"
                            onClick={() => {
                                setAdding(false);
                                setChosen([]);
                                setAddError(null);
                            }}
                        >
                            {t('web.cancel')}
                        </button>
                        <button type="submit" class="button small primary" data-ui="details-add-confirm" aria-disabled={busy() || !chosen().length ? 'true' : undefined}>
                            {t('web.messages.add')}
                        </button>
                    </div>
                </form>
            </Show>
            <Show when={failed()}>
                <p class="form-error" role="alert">
                    {problemText(failed())}
                </p>
            </Show>
            <Show when={loaded()}>
                <ul class="details-members" data-ui="details-members">
                    <For each={members()}>
                        {(m) => (
                            <PersonRow
                                ui="details-member"
                                attrs={{ id: m.profile.id }}
                                profile={m.profile}
                                avatarSize="xs"
                                showOnline={m.profile.id !== me()}
                                href={profilePath(m.profile)}
                                label={m.profile.id === me() ? t('web.messages.you') : m.profile.display_name}
                                trailing={
                                    <span class="details-member-end">
                                        <Show when={m.role === 'owner' || m.moderator}>
                                            <span class="chip" data-ui="details-role">
                                                {t(m.role === 'owner' ? 'web.messages.role.owner' : 'web.messages.role.moderator')}
                                            </span>
                                        </Show>
                                        <Show when={may().remove && m.profile.id !== me()}>
                                            <button type="button" class="button ghost icon small" data-ui="details-remove" aria-label={t('web.messages.remove_who', { name: m.profile.display_name })} title={t('web.messages.remove')} onClick={() => setAsking({ kind: 'remove', who: m.profile })}>
                                                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
                                                    <path d="M18 6 6 18M6 6l12 12" />
                                                </svg>
                                            </button>
                                        </Show>
                                    </span>
                                }
                            />
                        )}
                    </For>
                </ul>
                <Show when={cursor()}>
                    {(from) => (
                        <button type="button" class="button small" data-ui="details-more" onClick={() => void load(from())}>
                            {t('web.messages.more')}
                        </button>
                    )}
                </Show>
                <div class="details-end">
                    <button type="button" class="button small" data-ui="details-clear" onClick={() => setAsking({ kind: 'clear' })}>
                        {t('web.messages.clear')}
                    </button>
                    <button type="button" class="button small danger" data-ui="details-leave" onClick={() => setAsking({ kind: 'leave' })}>
                        {t(`web.messages.${may().leave}`)}
                    </button>
                </div>
            </Show>
            <Show when={ask()}>{(q) => <Question {...q()} onClosed={() => setAsking(null)} />}</Show>
        </div>
    );
}

/** A question before a write that can't be taken back: Cancel has focus; the answer's refusal is said in it. */
function Question(props: { title: string; text: string; yes: string; run: () => Promise<void>; onClosed: () => void }): JSX.Element {
    const [open, setOpen] = createSignal(true);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const go = async () => {
        if (busy()) return;
        setBusy(true);
        setError(null);
        try {
            await props.run();
            setOpen(false);
        } catch (e) {
            setError(e);
        } finally {
            setBusy(false);
        }
    };
    return (
        <Prompt
            open={open()}
            title={props.title}
            description={props.text}
            closeLabel={t('web.close')}
            initialFocus='[data-ui="question-cancel"]'
            onDismiss={(reason) => (reason === 'escape' || reason === 'close') && setOpen(false)}
            onSettled={(isOpen) => !isOpen && props.onClosed()}
        >
            <Show when={error()}>
                <p class="form-error" role="alert" data-ui="question-error">
                    {problemText(error())}
                </p>
            </Show>
            <div class="actions">
                <button type="button" class="button" data-ui="question-cancel" onClick={() => setOpen(false)}>
                    {t('web.cancel')}
                </button>
                <button type="button" class="button danger" data-ui="question-confirm" aria-disabled={busy() ? 'true' : undefined} onClick={() => void go()}>
                    {props.yes}
                </button>
            </div>
        </Prompt>
    );
}

// ---------- Search ----------

/** Search asks from two characters (`searchMessages`). */
const SEARCH_MIN = 2;

function Search(props: { c: Conversation; me: string | null; q: string; open: (m: Message) => (e: MouseEvent) => void }): JSX.Element {
    const id = createUniqueId();
    const [typed, setTyped] = createSignal(props.q);
    let field: HTMLInputElement | undefined;
    // The field has focus as the tab opens (the header's Search leads here); not again as the words change.
    onSettled(() => field?.focus({ preventScroll: true }));
    let timer: ReturnType<typeof setTimeout> | undefined;
    onCleanup(() => clearTimeout(timer));
    const go = (value: string) => navigate(detailsPath(props.c.id, 'search', value.trim()), { replace: true, scroll: false });
    const typing = (value: string) => {
        setTyped(value);
        clearTimeout(timer);
        timer = setTimeout(() => go(value), 400);
    };
    return (
        <div class="details-search" data-ui="details-search">
            <form
                role="search"
                onSubmit={(e) => {
                    e.preventDefault();
                    clearTimeout(timer);
                    go(typed());
                }}
            >
                <label class="visually-hidden" for={`${id}-q`}>
                    {t('web.messages.search_here')}
                </label>
                <input id={`${id}-q`} class="ui-input" type="search" data-ui="details-search-field" placeholder={t('web.messages.search_here')} value={typed()} maxlength="100" ref={(el: HTMLInputElement) => (field = el)} onInput={(e) => typing(e.currentTarget.value)} />
            </form>
            {/* Keyed by the words: new words are a new list. */}
            <Show when={props.q.length >= SEARCH_MIN ? props.q : null} keyed fallback={<p class="muted inbox-empty">{t('web.messages.search_min', { count: SEARCH_MIN })}</p>}>
                {(q) => {
                    const found = searchList(props.c.id, q);
                    return <FoundList found={found} empty={t('web.messages.search_none')} label={t('web.messages.search_hits')} row={(m) => <FoundRow m={m} me={props.me} href={conversationPath(props.c.id, m.id)} onOpen={props.open(m)} />} />;
                }}
            </Show>
        </div>
    );
}

// ---------- Saved here ----------

function SavedHere(props: { c: Conversation; me: string | null; open: (m: Message) => (e: MouseEvent) => void }): JSX.Element {
    const found = savedList(props.c.id);
    return (
        <div class="details-saved" data-ui="details-saved">
            <FoundList
                found={found}
                empty={t('web.messages.saved_here_none')}
                label={t('web.messages.saved_title')}
                row={(m) => (
                    <FoundRow m={m} me={props.me} href={conversationPath(props.c.id, m.id)} onOpen={props.open(m)}>
                        <Unsave m={m} onDone={() => found.drop(m.id)} />
                    </FoundRow>
                )}
            />
        </div>
    );
}
