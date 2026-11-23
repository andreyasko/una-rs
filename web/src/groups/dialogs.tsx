/**
 * What the group's header asks in a dialog (the dialog wrapper's `Prompt`:
 * Escape, the close icon and Cancel give up, focus goes back to the button
 * that opened it). Loaded when first asked, with UI SDK's dialog.
 *
 * - Leave: says what coming back takes, by the group's join policy.
 * - Share: the group's address, selected, to copy; the device's own share
 *   sheet beside it where the browser has one.
 * - Invite: people found by name (`GET /search/profiles`, once typing
 *   pauses, two characters at least), each with Invite; for moderators, an
 *   invite link (`POST /groups/{id}/invite-links`), shown once to copy, and
 *   revoked here while the dialog is open. una-rs lists no links, so one
 *   made earlier can't be revoked from here (docs/web-member-groups.md).
 */
import { createSignal, createUniqueId, For, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { activeProfile } from '../app/session';
import { Prompt } from '../ui/dialog';
import * as api from './api';
import { dateWords, type Asking } from './header';
import { linkUrl, type Group } from './model';

type Profile = Schemas['Profile'];

export function GroupDialog(props: { asking: Asking; group: Group; opener: HTMLElement | null; onLeave: () => Promise<void>; onClosed: () => void }): JSX.Element {
    const [open, setOpen] = createSignal(true);
    const close = () => setOpen(false);
    const settled = (isOpen: boolean) => isOpen || props.onClosed();
    const title = () =>
        props.asking === 'leave'
            ? t('web.groups.leave.title', { name: props.group.display_name })
            : props.asking === 'share'
              ? t('web.groups.share.title')
              : t('web.groups.invite.title', { name: props.group.display_name });
    return (
        <Prompt
            open={open()}
            title={title()}
            description={props.asking === 'leave' ? t(`web.groups.leave.text.${props.group.join_policy}`) : undefined}
            closeLabel={t('web.close')}
            initialFocus={props.asking === 'leave' ? '[data-ui="group-leave-cancel"]' : undefined}
            finalFocus={props.opener}
            onDismiss={close}
            onSettled={settled}
        >
            <Show when={props.asking === 'leave'}>
                <div class="actions" data-ui="group-leave-form">
                    <button type="button" class="button" data-ui="group-leave-cancel" onClick={close}>
                        {t('web.cancel')}
                    </button>
                    <button
                        type="button"
                        class="button danger"
                        data-ui="group-leave-confirm"
                        onClick={() => {
                            close();
                            void props.onLeave();
                        }}
                    >
                        {t('web.groups.leave')}
                    </button>
                </div>
            </Show>
            <Show when={props.asking === 'share'}>
                <Share group={props.group} close={close} />
            </Show>
            <Show when={props.asking === 'invite'}>
                <Invite group={props.group} close={close} />
            </Show>
        </Prompt>
    );
}

/** An address to copy, in a field that selects itself, with a Copy button that says when it did. */
function Copyable(props: { url: string; label: string; ui: string }): JSX.Element {
    const id = createUniqueId();
    const [said, setSaid] = createSignal('');
    let field: HTMLInputElement | undefined;
    const copy = async () => {
        field?.select();
        try {
            await navigator.clipboard.writeText(props.url);
            setSaid(t('web.groups.copied'));
        } catch {
            // Not allowed here (no secure context, a browser's policy): the address is selected, to copy by hand.
            setSaid(t('web.groups.copy_by_hand'));
        }
    };
    return (
        <div class="ui-field">
            <label class="ui-label" for={id}>
                {props.label}
            </label>
            <div class="copy-row">
                <input class="ui-input" id={id} data-ui={props.ui} readonly value={props.url} ref={(el) => (field = el)} onFocus={(e) => e.currentTarget.select()} />
                <button type="button" class="button" data-ui={`${props.ui}-copy`} onClick={() => void copy()}>
                    {t('web.groups.copy')}
                </button>
            </div>
            <p class="muted small" role="status" data-ui={`${props.ui}-said`}>
                {said()}
            </p>
        </div>
    );
}

function Share(props: { group: Group; close: () => void }): JSX.Element {
    const url = `${location.origin}/groups/${props.group.id}`;
    const share = () => void navigator.share?.({ title: props.group.display_name, url }).catch(() => {});
    return (
        <div class="stack" data-ui="group-share-form">
            <Copyable url={url} label={t('web.groups.share.link')} ui="group-share-link" />
            <div class="actions">
                <Show when={typeof navigator.share === 'function'}>
                    <button type="button" class="button" data-ui="group-share-device" onClick={share}>
                        {t('web.groups.share.device')}
                    </button>
                </Show>
                <button type="button" class="button primary" onClick={props.close}>
                    {t('web.close')}
                </button>
            </div>
        </div>
    );
}

function Invite(props: { group: Group; close: () => void }): JSX.Element {
    const searchId = createUniqueId();
    const [found, setFound] = createSignal<Profile[] | null>(null);
    const [failed, setFailed] = createSignal<unknown>(null);
    const [invited, setInvited] = createSignal<Record<string, true>>({});
    const [refused, setRefused] = createSignal<Record<string, unknown>>({});
    const [busy, setBusy] = createSignal<string | null>(null);
    let timer: ReturnType<typeof setTimeout> | undefined;
    let turn = 0;
    onCleanup(() => clearTimeout(timer));

    const search = (q: string) => {
        clearTimeout(timer);
        const mine = ++turn;
        if (q.trim().length < 2) {
            setFound(null);
            return;
        }
        // Once typing pauses: one search for what was typed, not one per key.
        timer = setTimeout(() => {
            api.people(q.trim()).then(
                (people) => mine === turn && (setFound(people.filter((p) => p.kind !== 'group' && p.id !== activeProfile()?.id)), setFailed(null)),
                (e: unknown) => mine === turn && setFailed(e),
            );
        }, 250);
    };
    const invite = async (p: Profile) => {
        if (busy()) return;
        setBusy(p.id);
        try {
            await api.invite(props.group.id, p.id);
            setInvited((x) => ({ ...x, [p.id]: true }));
            notify({ title: t('web.groups.invite.sent', { name: p.display_name }), kind: 'success' });
        } catch (e) {
            setRefused((x) => ({ ...x, [p.id]: e }));
        } finally {
            setBusy(null);
        }
    };
    return (
        <div class="stack" data-ui="group-invite-form">
            <div class="ui-field">
                <label class="ui-label" for={searchId}>
                    {t('web.groups.invite.search')}
                </label>
                <input class="ui-input" id={searchId} type="search" data-ui="group-invite-search" autocomplete="off" aria-describedby={`${searchId}-hint`} onInput={(e) => search(e.currentTarget.value)} />
                <span class="muted small" id={`${searchId}-hint`}>
                    {t('web.groups.invite.hint')}
                </span>
            </div>
            <Show when={failed()}>
                <p class="form-error" role="alert">
                    {problemText(failed())}
                </p>
            </Show>
            <p class="visually-hidden" role="status">
                {found() === null ? '' : t('web.groups.invite.found', { count: found()!.length })}
            </p>
            <Show when={found()}>
                {(people) => (
                    <Show when={people().length} fallback={<p class="muted" data-ui="group-invite-none">{t('web.groups.invite.none')}</p>}>
                        <ul class="group-people" data-ui="group-invite-found">
                            <For each={people()}>
                                {(p) => (
                                    <li data-id={p.id}>
                                        <span class="group-person">
                                            <span class="name">{p.display_name}</span>
                                            <Show when={p.handle}>
                                                <span class="muted">@{p.handle}</span>
                                            </Show>
                                        </span>
                                        <Show
                                            when={!invited()[p.id]}
                                            fallback={
                                                <span class="chip" data-ui="group-invite-done">
                                                    {t('web.groups.invite.done')}
                                                </span>
                                            }
                                        >
                                            <button
                                                type="button"
                                                class="button small"
                                                data-ui="group-invite-send"
                                                aria-label={t('web.groups.invite.who', { name: p.display_name })}
                                                aria-disabled={busy() ? 'true' : undefined}
                                                onClick={() => void invite(p)}
                                            >
                                                {t('web.groups.invite')}
                                            </button>
                                        </Show>
                                        <Show when={refused()[p.id]}>
                                            {(e) => (
                                                <span class="field-error" role="alert" data-ui="group-invite-error">
                                                    {problemText(e())}
                                                </span>
                                            )}
                                        </Show>
                                    </li>
                                )}
                            </For>
                        </ul>
                    </Show>
                )}
            </Show>
            <Show when={props.group.viewer?.can_moderate}>
                <InviteLink group={props.group} />
            </Show>
            <div class="actions">
                <button type="button" class="button primary" onClick={props.close}>
                    {t('web.close')}
                </button>
            </div>
        </div>
    );
}

/** An invite link: made here, shown once to copy, and revoked while it is still here. */
function InviteLink(props: { group: Group }): JSX.Element {
    const daysId = createUniqueId();
    const usesId = createUniqueId();
    const [link, setLink] = createSignal<Schemas['InviteLink'] | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const make = async (e: SubmitEvent) => {
        e.preventDefault();
        if (busy()) return;
        const form = new FormData(e.currentTarget as HTMLFormElement);
        const days = Number(form.get('days'));
        const uses = Number(form.get('max_uses'));
        setBusy(true);
        setError(null);
        try {
            setLink(await api.makeLink(props.group.id, { ...(days > 0 ? { days } : {}), ...(uses > 0 ? { max_uses: uses } : {}) }));
        } catch (err) {
            setError(err);
        } finally {
            setBusy(false);
        }
    };
    const revoke = async () => {
        const l = link();
        if (!l || busy()) return;
        setBusy(true);
        setError(null);
        try {
            await api.revokeLink(props.group.id, l.id);
            setLink(null);
            notify({ title: t('web.groups.link.revoked'), kind: 'success' });
        } catch (err) {
            setError(err);
        } finally {
            setBusy(false);
        }
    };
    return (
        <section class="group-link" data-ui="group-link" aria-labelledby={`${daysId}-title`}>
            <h3 id={`${daysId}-title`}>{t('web.groups.link.title')}</h3>
            <p class="muted small">{t('web.groups.link.text')}</p>
            <Show
                when={link()}
                fallback={
                    <form class="group-link-form" data-ui="group-link-form" onSubmit={make}>
                        <div class="ui-field">
                            <label class="ui-label" for={daysId}>
                                {t('web.groups.link.days')}
                            </label>
                            <input class="ui-input" id={daysId} name="days" type="number" min="1" max="365" inputmode="numeric" placeholder="14" />
                        </div>
                        <div class="ui-field">
                            <label class="ui-label" for={usesId}>
                                {t('web.groups.link.uses')}
                            </label>
                            <input class="ui-input" id={usesId} name="max_uses" type="number" min="1" max="10000" inputmode="numeric" />
                        </div>
                        <button type="submit" class="button" data-ui="group-link-make" aria-disabled={busy() ? 'true' : undefined}>
                            {t('web.groups.link.make')}
                        </button>
                    </form>
                }
            >
                {(l) => (
                    <div class="stack" data-ui="group-link-made">
                        <Copyable url={linkUrl(l(), location.origin, props.group.id)} label={t('web.groups.link.once')} ui="group-link-url" />
                        <p class="muted small">{t('web.groups.link.expires', { date: dateWords(l().expires_at) })}</p>
                        <div class="actions start">
                            <button type="button" class="button danger" data-ui="group-link-revoke" aria-disabled={busy() ? 'true' : undefined} onClick={() => void revoke()}>
                                {t('web.groups.link.revoke')}
                            </button>
                        </div>
                    </div>
                )}
            </Show>
            <Show when={error()}>
                <p class="form-error" role="alert" data-ui="group-link-error">
                    {problemText(error())}
                </p>
            </Show>
        </section>
    );
}
