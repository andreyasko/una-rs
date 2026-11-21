/**
 * Studio > Settings, skeleton: tabs for the settings groups, with the
 * site's name editable on the first. Saving is `PUT /admin/settings/site`,
 * an admin change: una-rs answers `403 confirmation_required` until the
 * session confirmed it's them, and the frame's confirm dialog takes it from
 * there.
 */
import { createMemo, createSignal, Errored, Loading, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Tabs } from '../ui/tabs';
import { get, send, type SettingsGroupInfo } from '../app/api';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { loadBranding } from '../app/site';
import { Placeholder } from './studio';

const unwrap = (e: unknown) => (typeof e === 'function' ? (e as () => unknown)() : e);

function SiteForm(): JSX.Element {
    const groups = createMemo(() => get<SettingsGroupInfo[]>('/admin/settings'));
    const [error, setError] = createSignal<unknown>(null);
    const [busy, setBusy] = createSignal(false);
    const site = () => groups().find((g) => g.key === 'site');
    // What was typed, kept apart from the stored value: the stored one is read again when anything
    // it depends on settles, and an input bound to it alone would lose the edit.
    const [typed, setTyped] = createSignal<string | null>(null);
    const save = async (e: SubmitEvent) => {
        e.preventDefault();
        if (busy()) return;
        const name = String(new FormData(e.currentTarget as HTMLFormElement).get('name') ?? '').trim();
        setBusy(true);
        setError(null);
        try {
            await send('PUT', '/admin/settings/site', { ...(site()?.value as object), name });
            await loadBranding();
            notify({ title: t('web.saved'), kind: 'success' });
        } catch (err) {
            setError(err);
        } finally {
            setBusy(false);
        }
    };
    return (
        <Errored fallback={(e: unknown) => <p class="form-error" role="alert">{problemText(unwrap(e))}</p>}>
            <Loading fallback={<div aria-busy="true" />}>
                <form class="stack" onSubmit={save} data-ui="site-form">
                    <label class="ui-field">
                        <span class="ui-label">{t('web.studio.settings.site_name')}</span>
                        <input class="ui-input" name="name" value={typed() ?? String((site()?.value as { name?: string } | undefined)?.name ?? '')}
                            onInput={(e) => setTyped(e.currentTarget.value)}
                            required maxlength={100} />
                    </label>
                    <Show when={error()}>
                        {(err) => (
                            <Show when={problemText(err())}>
                                {(text) => (
                                    <p class="form-error" role="alert">
                                        {text()}
                                    </p>
                                )}
                            </Show>
                        )}
                    </Show>
                    <div class="actions start">
                        <button type="submit" class="button primary" aria-disabled={busy() ? "true" : undefined} data-ui="site-save">
                            {t('web.save')}
                        </button>
                    </div>
                </form>
            </Loading>
        </Errored>
    );
}

export function Settings(): JSX.Element {
    return (
        <div class="card">
            <Tabs
                label={t('web.studio.area.settings')}
                tabs={[
                    { value: 'site', label: t('web.studio.settings.site'), panel: () => <SiteForm /> },
                    { value: 'email', label: t('web.studio.settings.email'), panel: () => <Placeholder api={['PUT /admin/settings/mail']} /> },
                    { value: 'roles', label: t('web.studio.settings.roles'), panel: () => <Placeholder api={['PUT /admin/settings/roles']} /> },
                ]}
            />
        </div>
    );
}
