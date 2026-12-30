/**
 * A group's details and policies, in its Settings section (`/groups/{id}/edit`,
 * for those `viewer.can_edit` says may): una-rs's `groups.edit` form, drawn
 * by the same renderer as every other form (forms/form.tsx), which sends only
 * what changed (`PATCH /groups/{id}`), so two admins changing different fields
 * don't undo each other. Saving stays here and keeps the answer, so the header
 * says the new name at once, and shows a new picture or cover (profiles/pictures.tsx). Under it, deleting the group, for its owner,
 * asks for the group's name to be typed first: it takes everything posted in it.
 */
import { createEffect, createMemo, createSignal, createUniqueId, lazy, Loading, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get } from '../app/api';
import { patient } from '../app/chunks';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { navigate } from '../app/router';
import type { Form } from '../forms/model';
import { Pictures } from '../profiles/pictures';
import * as api from './api';
import { type Group } from './model';
import { dropGroup, keepGroup } from './store';
import { Wait } from '../ui/wait';

const Confirm = lazy(patient(() => import('./confirm').then((m) => ({ default: m.Confirm }))));
const LayoutForm = lazy(patient(() => import('../forms/form').then((m) => ({ default: m.LayoutForm }))));

export function GroupForm(props: { group: Group }): JSX.Element {
    const id = createUniqueId();
    const [asking, setAsking] = createSignal(false);
    const [form, setForm] = createSignal<Form | null>(null);
    const [failed, setFailed] = createSignal<unknown>(null);
    let deleteButton: HTMLButtonElement | undefined;
    /** A suspended owner may delete the group still, and change nothing in it. */
    const edits = createMemo(() => !!props.group.viewer?.can_edit);
    // Followed, as the account's standing may change while this is open: the form goes with it, and is asked for anew.
    createEffect(edits, (may) => {
        setForm(null);
        setFailed(null);
        if (!may) return;
        get<Form>(`/forms/groups.edit?id=${encodeURIComponent(props.group.id)}`).then(
            (f) => edits() && setForm(f),
            (e: unknown) => edits() && setFailed(e),
        );
    });

    return (
        <div class="group-settings stack" data-ui="group-form">
            <Show when={!failed()} fallback={<p class="form-error" role="alert" data-ui="group-form-error">{problemText(failed())}</p>}>
                <Loading fallback={<Wait class="layout-form-place" />}>
                    <Show when={form()} fallback={<Show when={edits()}><Wait class="layout-form-place" /></Show>}>
                        {(f) => (
                            <>
                                <div class="block">
                                    <Pictures of={props.group} onAnswer={(now) => void keepGroup({ ...props.group, ...now })} />
                                </div>
                                <LayoutForm form={f()} onSaved={(answer) => void keepGroup(answer as Group)} />
                            </>
                        )}
                    </Show>
                    {/* With the form, not before it: drawn first, it would be pushed down when the form came. */}
                    <Show when={(form() || !edits()) && props.group.viewer?.can_delete && props.group}>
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
                </Loading>
            </Show>
        </div>
    );
}
