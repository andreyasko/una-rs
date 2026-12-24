/**
 * Settings > Your data (docs/web-member-settings.md, "Sections in detail"):
 *
 * - Download your data (server slice S3): what a copy holds, then its state
 *   from `GET /me/export`: Ask for a copy (the server asks for this
 *   session's recent confirmation, which the confirm dialog gives), being
 *   prepared with a mail to come (asked again when the tab is shown again,
 *   or with Check again; never on a timer), ready until a date with
 *   Download (a fresh link asked for at the press, since one works for
 *   minutes) and Delete (asked in the card first: the copy goes for good,
 *   `DELETE /me/export`, and the day it counts toward stays), or failed
 *   with Try again; and when another may be asked for.
 * - Delete your account, in a box of its own: what happens, said plainly as
 *   at once and for good (signed out everywhere, the profiles gone from the
 *   site, the address freed, no grace period); what stays, unless "Also
 *   delete what I wrote" (`delete_content`) is ticked; what may refuse it,
 *   before the button, for an administrator or a Studio owner; then the
 *   site's word for delete, typed; the server asks for this session's recent
 *   confirmation (with the authenticator's code when two-factor is on), and
 *   the confirm dialog gives it (app/send.ts). Done, the app is signed out
 *   and says so on the home page.
 *
 * A lazy chunk.
 */
import { createSignal, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Problem, type Me } from '../app/api';
import { catalog, t } from '../app/i18n';
import { notify } from '../app/notify';
import { fieldText, problemText } from '../app/problems';
import { useNavigate } from '../app/router';
import { send } from '../app/send';
import { signedOut } from '../app/session';
import { forgetDrafts } from '../compose/draft';
import { fileSize } from '../member/model';
import { loadExport, type DataExport, type MyExport } from './api';
import { deletionHolds, downloadPath, exportView, ownProfiles, typedWord } from './rules';
import { Failed, FieldError, problemCode } from './parts';
import { Wait } from '../ui/wait';

export function DataSection(props: { me: Me }): JSX.Element {
    return (
        <div class="settings-body" data-ui="settings-data">
            <ExportCard />
            <DeleteAccount me={props.me} />
        </div>
    );
}

/** A day, in the member's language: "1 December 2026". */
function day(at: string): string {
    try {
        return new Intl.DateTimeFormat(catalog()?.locale ?? 'en', { dateStyle: 'long' }).format(new Date(at));
    } catch {
        return at.slice(0, 10);
    }
}

function ExportCard(): JSX.Element {
    const [my, setMy] = createSignal<MyExport | null>(null);
    const [failure, setFailure] = createSignal<unknown>(null);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const load = () => {
        setFailure(null);
        return loadExport().then(setMy, setFailure);
    };
    queueMicrotask(() => void load());
    // While it is prepared, asked again when the person comes back to the tab (the mail may have come meanwhile).
    const shown = () => {
        if (document.visibilityState === 'visible' && my()?.export?.state === 'building') void load();
    };
    document.addEventListener('visibilitychange', shown);
    onCleanup(() => document.removeEventListener('visibilitychange', shown));
    const view = () => {
        const m = my();
        return m ? exportView(m, Date.now()) : null;
    };
    const run = async (write: () => Promise<unknown>) => {
        if (busy()) return;
        setBusy(true);
        setError(null);
        try {
            await write();
        } catch (e) {
            if (e instanceof Problem && e.dismissed) return;
            setError(e);
            // A day's limit says when in the answer it is read from.
            if (e instanceof Problem && e.code === 'rate_limited') void load();
            queueMicrotask(() => document.querySelector<HTMLElement>('[data-ui="export-error"]')?.focus());
        } finally {
            setBusy(false);
        }
    };
    const ask = () =>
        run(async () => {
            const made = await send<DataExport>('POST', '/me/export');
            setMy({ export: made, next_request_at: my()?.next_request_at ?? null });
            await load();
            queueMicrotask(() => document.querySelector<HTMLElement>('#export-heading')?.focus());
        });
    const download = () =>
        run(async () => {
            const fresh = await loadExport();
            setMy(fresh);
            const path = downloadPath(fresh.export?.download_url);
            if (!path) return;
            const a = document.createElement('a');
            a.href = path;
            a.download = '';
            a.hidden = true;
            document.body.append(a);
            a.click();
            a.remove();
        });
    // Delete asks in the card first: the copy goes for good, and the day it counts toward stays.
    const [asking, setAsking] = createSignal(false);
    let deleteButton: HTMLButtonElement | undefined;
    const cancelAsk = () => {
        setAsking(false);
        deleteButton?.focus();
    };
    const remove = () =>
        run(async () => {
            await send('DELETE', '/me/export');
            setAsking(false);
            notify({ title: t('web.settings.data.export.deleted'), kind: 'success' });
            await load();
            queueMicrotask(() => document.querySelector<HTMLElement>('#export-heading')?.focus());
        });
    const size = () => {
        const bytes = my()?.export?.size;
        if (bytes === null || bytes === undefined) return '';
        const [n, unit] = fileSize(bytes);
        return t(`web.size.${unit}`, { n });
    };

    return (
        <section class="card" aria-labelledby="export-heading" data-ui="settings-export" data-state={view()?.state}>
            <h2 id="export-heading" tabindex="-1">
                {t('web.settings.data.export')}
            </h2>
            <p class="muted">{t('web.settings.data.export.what')}</p>
            <Show when={view()} fallback={<Show when={failure()} fallback={<Wait part />}>{(f) => <Failed error={f()} retry={load} />}</Show>}>
                {(v) => (
                    <div class="stack" data-ui="export-state">
                        <Show when={v().state === 'building'}>
                            <p class="settings-note" role="status" data-ui="export-building">
                                {t('web.settings.data.export.building')}
                            </p>
                            <div class="actions start">
                                <button type="button" class="button small" data-ui="export-check" aria-disabled={busy() ? 'true' : undefined} onClick={() => void run(load)}>
                                    {t('web.settings.data.export.check')}
                                </button>
                            </div>
                        </Show>
                        <Show when={v().state === 'ready' && my()?.export}>
                            {(e) => (
                                <>
                                    <p class="settings-note" role="status" data-ui="export-ready">
                                        {t('web.settings.data.export.ready', { date: day(e().expires_at ?? ''), size: size() })}
                                    </p>
                                    <div class="actions start">
                                        <button type="button" class="button primary" data-ui="export-download" aria-disabled={busy() ? 'true' : undefined} onClick={() => void download()}>
                                            {t('web.settings.data.export.download')}
                                        </button>
                                        <Show when={v().canDelete}>
                                            <button type="button" class="button" data-ui="export-delete" aria-expanded={asking() ? 'true' : 'false'} aria-controls={asking() ? 'export-delete-ask' : undefined} ref={(el: HTMLButtonElement) => (deleteButton = el)} onClick={() => setAsking(!asking())}>
                                                {t('web.settings.data.export.delete')}
                                            </button>
                                        </Show>
                                    </div>
                                    <Show when={asking() && v().canDelete}>
                                        <div class="settings-ask" role="group" id="export-delete-ask" aria-label={t('web.settings.data.export.delete_confirm')} data-ui="export-delete-ask">
                                            <p>{t('web.settings.data.export.delete_text')}</p>
                                            <div class="actions start">
                                                <button type="button" class="button small danger" data-ui="export-delete-confirm" aria-disabled={busy() ? 'true' : undefined} ref={(el: HTMLButtonElement) => queueMicrotask(() => el.focus())} onClick={() => void remove()}>
                                                    {t('web.settings.data.export.delete_confirm')}
                                                </button>
                                                <button type="button" class="button small" data-ui="export-delete-cancel" onClick={cancelAsk}>
                                                    {t('web.cancel')}
                                                </button>
                                            </div>
                                        </div>
                                    </Show>
                                </>
                            )}
                        </Show>
                        <Show when={v().state === 'failed'}>
                            <p class="settings-note warn" role="status" data-ui="export-failed">
                                {t('web.settings.data.export.failed')}
                            </p>
                        </Show>
                        <Show when={v().canAsk}>
                            <div class="actions start">
                                <button type="button" class={v().state === 'ready' ? 'button' : 'button primary'} data-ui="export-ask" aria-disabled={busy() ? 'true' : undefined} onClick={() => void ask()}>
                                    {v().state === 'failed' ? t('web.settings.data.export.again') : v().state === 'ready' ? t('web.settings.data.export.ask_new') : t('web.settings.data.export.ask')}
                                </button>
                            </div>
                        </Show>
                        <Show when={v().nextAt}>{(at) => <p class="muted small" data-ui="export-next">{t('web.settings.data.export.next', { date: day(at()) })}</p>}</Show>
                    </div>
                )}
            </Show>
            <Show when={error()}>
                {(e) => (
                    <p class="form-error" role="alert" tabindex="-1" data-ui="export-error">
                        {problemText(e())}
                    </p>
                )}
            </Show>
        </section>
    );
}

function DeleteAccount(props: { me: Me }): JSX.Element {
    const navigate = useNavigate();
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [wordWrong, setWordWrong] = createSignal(false);
    const word = () => t('web.settings.data.delete.word');
    const holds = () => deletionHolds(props.me);
    const names = () =>
        ownProfiles(props.me.profiles)
            .map((p) => p.display_name)
            .join(', ');
    let root: HTMLFormElement | undefined;

    const submit = async (e: SubmitEvent) => {
        e.preventDefault();
        if (busy() || !root) return;
        const form = new FormData(root);
        setError(null);
        if (!typedWord(String(form.get('word') ?? ''), word())) {
            setWordWrong(true);
            queueMicrotask(() => root?.querySelector<HTMLElement>('input[name=word]')?.focus());
            return;
        }
        setWordWrong(false);
        setBusy(true);
        try {
            await send('POST', '/me/delete', { delete_content: form.get('delete_content') === 'on' });
            // The account is gone and so is the session: nothing of it stays in this browser.
            forgetDrafts();
            signedOut();
            navigate('/');
            notify({ title: t('web.settings.data.deleted'), kind: 'success' });
        } catch (err) {
            if (err instanceof Problem && err.dismissed) return;
            setError(err);
            queueMicrotask(() => (root?.querySelector<HTMLElement>('[aria-invalid="true"]') ?? root?.querySelector<HTMLElement>('[data-ui="delete-error"]'))?.focus());
        } finally {
            setBusy(false);
        }
    };
    const other = () => (error() ? problemText(error()) : '');

    return (
        <section class="card settings-danger" aria-labelledby="delete-heading" data-ui="settings-delete">
            <h2 id="delete-heading">{t('web.settings.data.delete')}</h2>
            <ul class="settings-facts">
                <li>{t('web.settings.data.delete.at_once')}</li>
                <li>{t('web.settings.data.delete.profiles', { names: names() })}</li>
                <li>{t('web.settings.data.delete.stays')}</li>
            </ul>
            <Show when={holds().admin || holds().owner}>
                <p class="settings-note warn" data-ui="delete-holds">
                    {holds().owner ? t('web.settings.data.delete.owner') : t('web.settings.data.delete.admin')}
                </p>
            </Show>
            <form class="stack settings-form" data-ui="delete-form" ref={(el: HTMLFormElement) => (root = el)} onSubmit={(e) => void submit(e)} novalidate>
                <div class="ui-field">
                    <label class="choice">
                        <input type="checkbox" name="delete_content" data-ui="delete-content" aria-describedby="delete-content-help" />
                        <span>{t('web.settings.data.delete.content')}</span>
                    </label>
                    <span class="muted small" id="delete-content-help">
                        {t('web.settings.data.delete.content.help')}
                    </span>
                </div>
                <label class="ui-field">
                    <span class="ui-label">{t('web.settings.data.delete.type', { word: word() })}</span>
                    <input class="ui-input" name="word" autocomplete="off" autocapitalize="characters" spellcheck={false} required data-ui="delete-word" aria-invalid={wordWrong() ? 'true' : undefined} aria-describedby={wordWrong() ? 'delete-word-error' : undefined} />
                    <FieldError id="delete-word-error" text={wordWrong() ? t('web.settings.data.delete.type_wrong', { word: word() }) : null} />
                </label>
                <Show when={other()}>
                    <p class="form-error" role="alert" tabindex="-1" data-ui="delete-error">
                        {other()}
                    </p>
                </Show>
                <div class="actions start">
                    <button type="submit" class="button danger" data-ui="delete-account" aria-disabled={busy() ? 'true' : undefined}>
                        {t('web.settings.data.delete.button')}
                    </button>
                </div>
            </form>
        </section>
    );
}
