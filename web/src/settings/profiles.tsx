/**
 * Settings > Your profiles (docs/web-member-settings.md, "Sections in
 * detail"): the account's people and organizations from `/me`, each with its
 * picture, name, kind and handle; Acting now, or Switch; Edit, its page,
 * where its header edits it; Delete after a question in the row, with "also
 * delete what it wrote" (`delete_content`), said plainly as at once and for
 * good. The account's last profile isn't offered for deletion, with why and
 * what to do instead; a profile that owns groups or holds the site's last
 * administrator role is refused by una-rs, said in the row. Deleting asks for
 * a recent confirmation (the dialog, app/send.ts). New profile leads to the
 * form (new-profile.tsx), where the account may make one. A lazy chunk.
 */
import { createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Problem, type Me } from '../app/api';
import { switchProfile } from '../app/auth';
import { gate, profilePath } from '../app/embedded';
import { answers } from '../app/gate';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { send } from '../app/send';
import { loadMe } from '../app/session';
import { Avatar } from '../frame/frame';
import { ownProfiles, profileKept } from './rules';
import { NEW_PROFILE } from './routes';

/** The permission making a profile takes (`identity.profiles.create`). */
const CREATE = 'identity.profiles.create';
const here = (path: string) => {
    const g = gate();
    return !g || answers(g.member_routes, path);
};

export function ProfilesSection(props: { me: Me }): JSX.Element {
    const [said, setSaid] = createSignal('');
    const [asking, setAsking] = createSignal<string | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<{ profile: string; words: string } | null>(null);
    const profiles = () => ownProfiles(props.me.profiles);
    const kept = () => profileKept(props.me.profiles);
    const canMake = () => props.me.permissions.includes(CREATE) && here(NEW_PROFILE);

    const choose = async (id: string, name: string) => {
        if (busy()) return;
        setBusy(true);
        try {
            await switchProfile(id);
            setSaid(t('web.settings.profiles.acting', { name }));
        } catch (e) {
            notify({ title: problemText(e), kind: 'error' });
        } finally {
            setBusy(false);
        }
    };
    const remove = async (id: string, name: string, everything: boolean) => {
        if (busy()) return;
        setBusy(true);
        setError(null);
        try {
            await send('DELETE', `/profiles/${encodeURIComponent(id)}${everything ? '?delete_content=true' : ''}`);
            setAsking(null);
            await loadMe().catch(() => null);
            setSaid(t('web.settings.profiles.deleted', { name }));
            queueMicrotask(() => document.querySelector<HTMLElement>('[data-ui="settings-profiles"] h2')?.focus());
        } catch (e) {
            if (!(e instanceof Problem && e.dismissed)) setError({ profile: id, words: problemText(e) });
        } finally {
            setBusy(false);
        }
    };

    return (
        <div class="settings-body" data-ui="settings-profiles">
            <section class="card" aria-labelledby="profiles-heading">
                <h2 id="profiles-heading" tabindex="-1">
                    {t('web.settings.profiles.title')}
                </h2>
                <p class="muted small">{t('web.settings.profiles.about')}</p>
                <p class="muted small" role="status" data-ui="profiles-said">
                    {said()}
                </p>
                <ul class="rows settings-rows">
                    <For each={profiles()} keyed={(p) => p.id}>
                        {(p) => {
                            const acting = () => p().id === props.me.active_profile_id;
                            return (
                                <li class="settings-row" data-ui="settings-profile" data-profile={p().id} data-kind={p().kind} data-acting={acting() ? 'true' : 'false'}>
                                    <div class="settings-row-head settings-person">
                                        <Avatar name={p().display_name} src={p().avatar} />
                                        <div class="grow">
                                            <strong class="settings-person-name">{p().display_name}</strong>
                                            <p class="muted small">
                                                {t(`form.identity.new_profile.kind.${p().kind}`)}
                                                <Show when={p().handle}>
                                                    {' · '}@{p().handle}
                                                </Show>
                                            </p>
                                        </div>
                                        <div class="actions start settings-row-actions">
                                            <Show
                                                when={!acting()}
                                                fallback={
                                                    <span class="chip accent" data-ui="profile-acting">
                                                        {t('web.settings.profiles.acting_now')}
                                                    </span>
                                                }
                                            >
                                                <button type="button" class="button small" data-ui="profile-switch" aria-label={t('web.settings.profiles.switch_named', { name: p().display_name })} aria-disabled={busy() ? 'true' : undefined} onClick={() => void choose(p().id, p().display_name)}>
                                                    {t('web.settings.switch')}
                                                </button>
                                            </Show>
                                            <a class="button small" href={profilePath(p())} data-ui="profile-edit-link" aria-label={t('web.settings.profiles.edit_named', { name: p().display_name })}>
                                                {t('web.settings.profiles.edit')}
                                            </a>
                                            <button
                                                type="button"
                                                class="button small"
                                                data-ui="profile-delete"
                                                aria-label={t('web.settings.profiles.delete_named', { name: p().display_name })}
                                                aria-disabled={kept() || busy() ? 'true' : undefined}
                                                aria-describedby={kept() ? 'profiles-kept' : undefined}
                                                aria-expanded={asking() === p().id ? 'true' : 'false'}
                                                onClick={() => !kept() && (setError(null), setAsking(asking() === p().id ? null : p().id))}
                                            >
                                                {t('web.settings.profiles.delete')}
                                            </button>
                                        </div>
                                    </div>
                                    <Show when={asking() === p().id}>
                                        <Ask name={p().display_name} busy={busy()} error={error()?.profile === p().id ? error()!.words : ''} done={(everything) => void remove(p().id, p().display_name, everything)} cancel={() => (setAsking(null), queueMicrotask(() => document.querySelector<HTMLElement>(`[data-ui="settings-profile"][data-profile="${CSS.escape(p().id)}"] [data-ui="profile-delete"]`)?.focus()))} />
                                    </Show>
                                </li>
                            );
                        }}
                    </For>
                </ul>
                <Show when={kept()}>
                    <p class="muted small" id="profiles-kept" data-ui="profiles-kept">
                        {t('web.settings.profiles.last')}{' '}
                        <Show when={here('/settings/data')}>
                            <a href="/settings/data">{t('web.settings.profiles.last.link')}</a>
                        </Show>
                    </p>
                </Show>
            </section>
            <section class="card" aria-labelledby="profiles-new-heading">
                <h2 id="profiles-new-heading">{t('page.new_profile')}</h2>
                <Show when={canMake()} fallback={<p class="muted small" data-ui="profiles-cannot">{t('web.settings.profiles.cannot')}</p>}>
                    <p class="muted small">{t('web.settings.profiles.new.about')}</p>
                    <div class="actions start">
                        <a class="button small primary" href={NEW_PROFILE} data-ui="profiles-new">
                            {t('web.settings.profiles.make')}
                        </a>
                    </div>
                </Show>
            </section>
        </div>
    );
}

/** The question before a profile goes: what happens, at once and for good, and whether what it wrote goes too. */
function Ask(props: { name: string; busy: boolean; error: string; done: (everything: boolean) => void; cancel: () => void }): JSX.Element {
    let box: HTMLInputElement | undefined;
    return (
        <div class="settings-ask" role="group" aria-label={t('web.settings.profiles.delete_named', { name: props.name })} data-ui="profile-delete-ask">
            <p>{t('web.settings.profiles.delete_text', { name: props.name })}</p>
            <label class="choice">
                <input type="checkbox" data-ui="profile-delete-content" ref={(el: HTMLInputElement) => (box = el)} aria-describedby="profile-delete-content-help" />
                <span>{t('web.settings.profiles.delete_content')}</span>
            </label>
            <p class="muted small" id="profile-delete-content-help">
                {t('web.settings.profiles.delete_content.help')}
            </p>
            <Show when={props.error}>
                <p class="form-error" role="alert" data-ui="form-error">
                    {props.error}
                </p>
            </Show>
            <div class="actions start">
                <button type="button" class="button small danger" data-ui="profile-delete-confirm" aria-disabled={props.busy ? 'true' : undefined} ref={(el: HTMLButtonElement) => queueMicrotask(() => el.focus())} onClick={() => props.done(!!box?.checked)}>
                    {t('web.settings.profiles.delete_named', { name: props.name })}
                </button>
                <button type="button" class="button small" onClick={props.cancel}>
                    {t('web.cancel')}
                </button>
            </div>
        </div>
    );
}
