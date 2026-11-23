/**
 * A group's details and policies as a form: a new group's at `/groups/new`,
 * an existing one's in its Settings section (`/groups/{id}/edit`, for those
 * `viewer.can_edit` says may), with deleting the group under it for its
 * owner. Worded by the groups module's catalog (`form.groups.*`, UNA's
 * words); a field una-rs refuses says why under it, focus on the first.
 *
 * An edit sends only what changed (`PATCH /groups/{id}`), so two admins
 * changing different fields don't undo each other. Deleting asks for the
 * group's name to be typed first: it takes everything posted in it.
 */
import { createSignal, createUniqueId, For, lazy, Loading, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { patient } from '../app/chunks';
import { has, t } from '../app/i18n';
import { notify } from '../app/notify';
import { navigate } from '../app/router';
import { fieldWords, refusalWords } from '../social/words';
import * as api from './api';
import { changes, POLICIES, type Details, type Group } from './model';
import { dropGroup, keepGroup } from './store';

const Confirm = lazy(patient(() => import('./confirm').then((m) => ({ default: m.Confirm }))));

const FIELDS = ['display_name', 'handle', 'about', 'visibility', 'join_policy', 'post_policy'];

export function GroupForm(props: { group: Group | null }): JSX.Element {
    const id = createUniqueId();
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [asking, setAsking] = createSignal(false);
    let form: HTMLFormElement | undefined;
    let deleteButton: HTMLButtonElement | undefined;
    const g = props.group;
    const start: Details = {
        display_name: g?.display_name ?? '',
        handle: g?.handle ?? '',
        about: g?.about ?? '',
        visibility: g?.visibility ?? 'public',
        join_policy: g?.join_policy ?? 'open',
        post_policy: g?.post_policy ?? 'members',
    };

    const read = (): Details => {
        const f = new FormData(form);
        const s = (k: keyof Details) => String(f.get(k) ?? start[k]);
        return {
            display_name: s('display_name'),
            handle: s('handle'),
            about: s('about'),
            visibility: s('visibility') as Details['visibility'],
            join_policy: s('join_policy') as Details['join_policy'],
            post_policy: s('post_policy') as Details['post_policy'],
        };
    };

    async function submit(e: SubmitEvent) {
        e.preventDefault();
        if (busy()) return;
        setBusy(true);
        setError(null);
        try {
            const body = changes(props.group, read());
            if (props.group) {
                keepGroup(Object.keys(body).length ? await api.update(props.group.id, body) : props.group);
                notify({ title: t('web.saved'), kind: 'success' });
            } else {
                const made = keepGroup(await api.create(body));
                notify({ title: t('web.groups.created', { name: made.display_name }), kind: 'success' });
                navigate(`/groups/${made.id}`);
            }
        } catch (err) {
            setError(err);
            // Focus on the first field una-rs refused, which says why under it.
            queueMicrotask(() => form?.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus());
        } finally {
            setBusy(false);
        }
    }

    const word = (field: string) => t(`form.groups.${field}`);
    const invalid = (field: string) => (fieldWords(error(), field) ? 'true' : undefined);
    const said = (field: string) => (
        <Show when={fieldWords(error(), field)}>
            {(w) => (
                <span class="field-error" id={`${id}-${field}-error`} data-ui="field-error" data-field={field}>
                    {w()}
                </span>
            )}
        </Show>
    );
    const described = (field: string, help?: boolean) => [fieldWords(error(), field) ? `${id}-${field}-error` : '', help ? `${id}-${field}-help` : ''].filter(Boolean).join(' ') || undefined;
    const choice = (field: keyof typeof POLICIES) => (
        <fieldset class="group-choices" data-ui={`group-field-${field}`}>
            <legend class="ui-label">{word(field)}</legend>
            <Show when={has(`form.groups.${field}.help`)}>
                <p class="muted small" id={`${id}-${field}-help`}>
                    {t(`form.groups.${field}.help`)}
                </p>
            </Show>
            <For each={POLICIES[field]}>
                {(value) => (
                    <label class="choice">
                        <input type="radio" name={field} value={value} checked={start[field] === value} aria-describedby={described(field, has(`form.groups.${field}.help`))} />
                        <span>{t(`form.groups.${field}.${value}`)}</span>
                    </label>
                )}
            </For>
            {said(field)}
        </fieldset>
    );

    return (
        <div class="group-settings stack">
            <form class="stack group-form" data-ui="group-form" ref={(el) => (form = el)} onSubmit={(e) => void submit(e)} novalidate>
                <div class="ui-field">
                    <label class="ui-label" for={`${id}-name`}>
                        {word('display_name')}
                    </label>
                    <input class="ui-input" id={`${id}-name`} name="display_name" required maxlength="100" value={start.display_name} aria-invalid={invalid('display_name')} aria-describedby={described('display_name')} />
                    {said('display_name')}
                </div>
                <div class="ui-field">
                    <label class="ui-label" for={`${id}-handle`}>
                        {word('handle')}
                    </label>
                    <input class="ui-input" id={`${id}-handle`} name="handle" maxlength="30" autocomplete="off" spellcheck={false} value={start.handle} aria-invalid={invalid('handle')} aria-describedby={described('handle', true)} />
                    <span class="muted small" id={`${id}-handle-help`}>
                        {t('form.groups.handle.help')}
                    </span>
                    {said('handle')}
                </div>
                <div class="ui-field">
                    <label class="ui-label" for={`${id}-about`}>
                        {word('about')}
                    </label>
                    <textarea class="ui-input" id={`${id}-about`} name="about" rows="4" maxlength="5000" aria-invalid={invalid('about')} aria-describedby={described('about')} value={start.about} />
                    {said('about')}
                </div>
                {choice('visibility')}
                {choice('join_policy')}
                {choice('post_policy')}
                <Show when={error() && refusalWords(error(), ...FIELDS)}>
                    {(w) => (
                        <p class="form-error" role="alert" data-ui="group-form-error">
                            {w()}
                        </p>
                    )}
                </Show>
                <div class="actions start">
                    <button type="submit" class="button primary" data-ui="group-save" aria-disabled={busy() ? 'true' : undefined}>
                        {props.group ? t('web.save') : t('web.groups.new.submit')}
                    </button>
                </div>
            </form>
            <Show when={props.group?.viewer?.can_delete && props.group}>
                {(gr) => (
                    <section class="group-danger" data-ui="group-danger" aria-labelledby={`${id}-danger`}>
                        <h2 id={`${id}-danger`}>{t('web.groups.delete')}</h2>
                        <p class="muted">{t('web.groups.delete.text')}</p>
                        <p class="muted">{t('web.groups.transfer.hint')}</p>
                        <div class="actions start">
                            <button type="button" class="button danger" data-ui="group-delete" aria-haspopup="dialog" ref={(el) => (deleteButton = el)} onClick={() => setAsking(true)}>
                                {t('web.groups.delete')}
                            </button>
                        </div>
                        <Show when={asking()}>
                            <Loading>
                                <Confirm
                                    title={t('web.groups.delete.title', { name: gr().display_name })}
                                    text={t('web.groups.delete.text')}
                                    confirm={t('web.groups.delete')}
                                    danger
                                    typed={{ label: t('web.groups.delete.type', { name: gr().display_name }), value: gr().display_name }}
                                    opener={deleteButton ?? null}
                                    onConfirm={async () => {
                                        await api.remove(gr().id);
                                        dropGroup(gr().id);
                                        notify({ title: t('web.groups.deleted', { name: gr().display_name }), kind: 'success' });
                                        navigate('/groups', { replace: true });
                                    }}
                                    onClosed={() => setAsking(false)}
                                />
                            </Loading>
                        </Show>
                    </section>
                )}
            </Show>
        </div>
    );
}
