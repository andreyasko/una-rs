/**
 * Where you're signed in (docs/web-member-settings.md, "Sign-in and
 * security"): the account's sessions, this browser first and then the most
 * recently seen, each with its browser and system from the user agent (or
 * the app that signed in, `client`), the address it last came from, when
 * it started and was last seen; Sign out on each other one, and Sign out
 * others at the top (`POST /me/sessions/revoke-others`, one statement);
 * the push devices a session takes notifications on beneath it, with Stop.
 * A short list (`SHORT_LISTS`), asked again when something here ends
 * sessions (a new password, a link removed).
 */
import { createEffect, createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Problem, type Me } from '../app/api';
import { t } from '../app/i18n';
import { problemText } from '../app/problems';
import { send } from '../app/send';
import { When } from '../member/parts';
import { loadSessions, type Session } from './api';
import { deviceOf, sessionOrder } from './model';
import { Failed } from './parts';
import { Wait } from '../ui/wait';

/** What a session is called: its app, else its browser on its system, else that it isn't known. */
export function deviceName(s: Session): string {
    if (s.client) return s.client;
    const d = deviceOf(s.user_agent);
    if (d.browser && d.os) return t('web.settings.sessions.device', { browser: d.browser, os: d.os });
    if (d.browser || d.os) return (d.browser ?? d.os)!;
    return s.kind === 'native' ? t('web.settings.sessions.app') : t('web.settings.sessions.unknown');
}

export function Sessions(props: { me: Me; ended: number }): JSX.Element {
    const [list, setList] = createSignal<Session[] | null>(null);
    const [failure, setFailure] = createSignal<unknown>(null);
    const [busy, setBusy] = createSignal<string | null>(null);
    const [error, setError] = createSignal<unknown>(null);
    const [said, setSaid] = createSignal('');
    const load = () => {
        setFailure(null);
        return loadSessions().then((l) => setList(sessionOrder(l)), setFailure);
    };
    createEffect(
        () => props.ended,
        () => void load(),
    );
    const run = async (key: string, write: () => Promise<unknown>, words: (r: unknown) => string, focus?: string) => {
        if (busy()) return;
        setBusy(key);
        setError(null);
        try {
            const r = await write();
            await load();
            setSaid(words(r));
            queueMicrotask(() => document.querySelector<HTMLElement>(focus ?? '#sessions-heading')?.focus());
        } catch (e) {
            if (!(e instanceof Problem && e.dismissed)) setError(e);
        } finally {
            setBusy(null);
        }
    };
    const others = () => (list() ?? []).filter((s) => !s.current);
    return (
        <section class="card" id="sessions" aria-labelledby="sessions-heading" data-ui="settings-sessions">
            <div class="settings-row-head">
                <h2 id="sessions-heading" class="grow" tabindex="-1">
                    {t('web.settings.sessions.title')}
                </h2>
                <Show when={others().length}>
                    <button
                        type="button"
                        class="button small"
                        data-ui="sessions-revoke-others"
                        aria-disabled={busy() ? 'true' : undefined}
                        onClick={() =>
                            void run(
                                'others',
                                () => send<{ revoked: number }>('POST', '/me/sessions/revoke-others'),
                                (r) => t('web.settings.sessions.others_out', { count: (r as { revoked: number }).revoked }),
                            )
                        }
                    >
                        {t('web.settings.sessions.sign_out_others')}
                    </button>
                </Show>
            </div>
            <p class="muted small" role="status" data-ui="sessions-said">
                {said()}
            </p>
            <Show when={list()} fallback={<Show when={failure()} fallback={<Wait part />}>{(f) => <Failed error={f()} retry={load} />}</Show>}>
                {(l) => (
                    <ul class="rows settings-rows" data-ui="sessions-list">
                        <For each={l()} keyed={(s) => s.id}>
                            {(s) => (
                                <li class="settings-row" data-ui="session" data-id={s().id} data-current={s().current ? 'true' : undefined}>
                                    <div class="settings-row-head">
                                        <div class="grow">
                                            <strong data-ui="session-name">{deviceName(s())}</strong>{' '}
                                            <Show when={s().current}>
                                                <span class="chip accent" data-ui="session-this">
                                                    {t('web.settings.sessions.this')}
                                                </span>
                                            </Show>
                                            <p class="muted small">
                                                <Show when={s().ip}>
                                                    {s().ip}
                                                    {' · '}
                                                </Show>
                                                {t('web.settings.sessions.started')} <When at={s().created_at} />
                                                <Show when={!s().current}>
                                                    {' · '}
                                                    {t('web.settings.sessions.seen')} <When at={s().last_seen_at} />
                                                </Show>
                                            </p>
                                        </div>
                                        <Show when={!s().current}>
                                            <button
                                                type="button"
                                                class="button small"
                                                data-ui="session-sign-out"
                                                aria-label={t('web.settings.sessions.sign_out_named', { name: deviceName(s()) })}
                                                aria-disabled={busy() ? 'true' : undefined}
                                                onClick={() => void run(s().id, () => send('DELETE', `/me/sessions/${s().id}`), () => t('web.settings.sessions.signed_out', { name: deviceName(s()) }))}
                                            >
                                                {t('web.settings.sessions.sign_out')}
                                            </button>
                                        </Show>
                                    </div>
                                    <Show when={s().push_devices.length}>
                                        <ul class="settings-devices">
                                            <For each={s().push_devices}>
                                                {(d) => (
                                                    <li class="settings-row-head" data-ui="push-device" data-id={d.id}>
                                                        <span class="grow muted small">{t('web.settings.sessions.push', { app: d.app ?? d.provider })}</span>
                                                        <button
                                                            type="button"
                                                            class="button small"
                                                            data-ui="push-device-stop"
                                                            aria-disabled={busy() ? 'true' : undefined}
                                                            onClick={() => void run(d.id, () => send('DELETE', `/me/push-devices/${d.id}`), () => t('web.settings.sessions.push_stopped'))}
                                                        >
                                                            {t('web.settings.sessions.stop')}
                                                        </button>
                                                    </li>
                                                )}
                                            </For>
                                        </ul>
                                    </Show>
                                </li>
                            )}
                        </For>
                    </ul>
                )}
            </Show>
            <Show when={error()}>
                <p class="form-error" role="alert" data-ui="form-error">
                    {problemText(error())}
                </p>
            </Show>
        </section>
    );
}
