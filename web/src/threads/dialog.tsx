/**
 * Making a channel and changing one (docs/web-member-threads.md, "Making
 * channels"): its name, what it is for, who reads it and who starts threads
 * in it; and, for one that is there, archiving it, which closes it to new
 * messages and can be undone here. Its name in the API is made from the name
 * people see, with a number after it when the group has that one already.
 * Loaded when first asked, with UI SDK's dialog.
 */
import { createSignal, createUniqueId, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Problem } from '../app/api';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { fieldWords, refusalWords } from '../social/words';
import { Prompt } from '../ui/dialog';
import * as api from './api';
import { slugOf, type Channel } from './model';

/** How many names in the API are tried for a new channel before the group is told to choose another. */
const TRIES = 20;

const taken = (e: unknown): boolean => e instanceof Problem && e.code === 'slug_taken';

/** Makes the channel under the first name in the API that the group hasn't used. */
async function make(channel: Omit<api.NewChannel, 'slug'>): Promise<Channel> {
    for (let nth = 1; ; nth++) {
        try {
            return await api.makeChannel({ ...channel, slug: slugOf(channel.name, nth) });
        } catch (e) {
            if (!taken(e) || nth === TRIES) throw e;
        }
    }
}

export function ChannelDialog(props: { group: string; channel: Channel | null; opener: HTMLElement | null; onSaved: (c: Channel) => void; onClosed: () => void }): JSX.Element {
    const [open, setOpen] = createSignal(true);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const nameId = createUniqueId();
    const purposeId = createUniqueId();
    const readersId = createUniqueId();
    const startersId = createUniqueId();
    // As it was when the dialog opened: the page behind may hear of a change while it is being filled in.
    const was = props.channel;
    const close = () => setOpen(false);

    // A channel made opens, which says enough; a change to one is said.
    const write = async (run: () => Promise<Channel>, done?: string) => {
        if (busy()) return;
        setBusy(true);
        setError(null);
        try {
            const channel = await run();
            if (done) notify({ title: done, kind: 'success' });
            close();
            props.onSaved(channel);
        } catch (e) {
            setError(e);
        } finally {
            setBusy(false);
        }
    };
    const submit = (e: SubmitEvent & { currentTarget: HTMLFormElement }) => {
        e.preventDefault();
        const form = new FormData(e.currentTarget);
        const fields = {
            name: String(form.get('name') ?? '').trim(),
            purpose: String(form.get('purpose') ?? '').trim(),
            readers: form.get('readers') === 'everyone' ? 'everyone' : 'members',
            starters: form.get('starters') === 'admins' ? 'admins' : 'members',
        } satisfies api.ChannelChanges;
        if (was) void write(() => api.changeChannel(was.id, fields), t('web.threads.saved'));
        else void write(() => make({ context_id: props.group, ...fields }));
    };
    const nameError = () => fieldWords(error(), 'name');
    const purposeError = () => fieldWords(error(), 'purpose');
    const other = () => (error() ? refusalWords(error(), 'name', 'purpose') : '');

    return (
        <Prompt
            open={open()}
            title={t(was ? 'web.threads.edit_channel' : 'web.threads.new_channel')}
            closeLabel={t('web.close')}
            finalFocus={props.opener}
            onDismiss={close}
            onSettled={(isOpen) => isOpen || props.onClosed()}
        >
            <form class="stack" data-ui="channel-form" onSubmit={submit}>
                <div class="ui-field">
                    <label class="ui-label" for={nameId}>
                        {t('web.threads.name')}
                    </label>
                    <input
                        class="ui-input"
                        id={nameId}
                        name="name"
                        required
                        maxlength="80"
                        autocomplete="off"
                        value={was?.name ?? ''}
                        aria-invalid={nameError() ? 'true' : undefined}
                        aria-describedby={nameError() ? `${nameId}-error` : undefined}
                    />
                    <Show when={nameError()}>
                        <p class="field-error" id={`${nameId}-error`}>
                            {nameError()}
                        </p>
                    </Show>
                </div>
                <div class="ui-field">
                    <label class="ui-label" for={purposeId}>
                        {t('web.threads.purpose')}
                    </label>
                    <input
                        class="ui-input"
                        id={purposeId}
                        name="purpose"
                        maxlength="500"
                        autocomplete="off"
                        value={was?.purpose ?? ''}
                        aria-invalid={purposeError() ? 'true' : undefined}
                        aria-describedby={purposeError() ? `${purposeId}-error` : undefined}
                    />
                    <Show when={purposeError()}>
                        <p class="field-error" id={`${purposeId}-error`}>
                            {purposeError()}
                        </p>
                    </Show>
                </div>
                <div class="ui-field">
                    <label class="ui-label" for={readersId}>
                        {t('web.threads.readers')}
                    </label>
                    <select class="ui-input" id={readersId} name="readers" aria-describedby={`${readersId}-help`}>
                        <option value="members" selected={was?.readers !== 'everyone'}>
                            {t('web.threads.readers.members')}
                        </option>
                        <option value="everyone" selected={was?.readers === 'everyone'}>
                            {t('web.threads.readers.everyone')}
                        </option>
                    </select>
                    <p class="muted small" id={`${readersId}-help`}>
                        {t('web.threads.readers.help')}
                    </p>
                </div>
                <div class="ui-field">
                    <label class="ui-label" for={startersId}>
                        {t('web.threads.starters')}
                    </label>
                    <select class="ui-input" id={startersId} name="starters" aria-describedby={`${startersId}-help`}>
                        <option value="members" selected={was?.starters !== 'admins'}>
                            {t('web.threads.starters.members')}
                        </option>
                        <option value="admins" selected={was?.starters === 'admins'}>
                            {t('web.threads.starters.admins')}
                        </option>
                    </select>
                    <p class="muted small" id={`${startersId}-help`}>
                        {t('web.threads.starters.help')}
                    </p>
                </div>
                <Show when={other()}>
                    <p class="form-error" role="alert" data-ui="channel-error">
                        {other()}
                    </p>
                </Show>
                <div class="actions">
                    <Show when={was}>
                        {(c) => (
                            <button
                                type="button"
                                class="button"
                                data-ui="channel-archive"
                                aria-disabled={busy() ? 'true' : undefined}
                                onClick={() => {
                                    const archived = c().archived_at === null;
                                    void write(() => api.changeChannel(c().id, { archived }), t(archived ? 'web.threads.archive.done' : 'web.threads.unarchive.done'));
                                }}
                            >
                                {t(c().archived_at === null ? 'web.threads.archive' : 'web.threads.unarchive')}
                            </button>
                        )}
                    </Show>
                    <button type="button" class="button" onClick={close}>
                        {t('web.cancel')}
                    </button>
                    <button type="submit" class="button primary" data-ui="channel-save" aria-disabled={busy() ? 'true' : undefined}>
                        {t(was ? 'web.save' : 'web.threads.make')}
                    </button>
                </div>
            </form>
        </Prompt>
    );
}
