/**
 * `/settings/notifications`: how the acting profile gets each kind of
 * notification, channel by channel (on the site, by email, by push), in
 * UNA's groups, and the account's two email switches above them
 * (`GET` and `PUT /me/notification-settings`, `PATCH /me`). Built in 4b
 * as a page of its own; since 4k a section of settings
 * (docs/web-member-settings.md), whose screen gives it its heading.
 *
 * Every switch saves as it is pressed, one change a request; while it
 * saves it can't be pressed again, and a refusal puts it back and says
 * why. The words are the catalog's: a kind's name is its module's
 * (`<module>.notification.<name>.label`), the groups' and channels' are
 * una-notify's.
 *
 * A column is off as a whole when nothing can go out on it: email while
 * the account's notification emails are off, push until a device takes it
 * (this app registers none: docs/web-member-notifications.md).
 */
import { createEffect, createSignal, For, Match, Show, Switch } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../app/api';
import { has, t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { send } from '../app/send';
import { loadMe, me } from '../app/session';
import { cellKey, cellOf, groupsOf, labelKey, mergeSaved, offered, withCell, type Channel, type Setting } from '../notifications/logic';
import { Wait } from '../ui/wait';
import '../notifications/notifications.css';

type EmailSwitch = 'email_notifications' | 'email_news';
const EMAILS: EmailSwitch[] = ['email_notifications', 'email_news'];

export function NotificationSettings(): JSX.Element {
    const [list, setList] = createSignal<Setting[] | null>(null);
    const [failure, setFailure] = createSignal<unknown>(null);
    const [saving, setSaving] = createSignal<ReadonlySet<string>>(new Set());
    let shown: Setting[] | null = null;
    let busy = new Set<string>();
    let round = 0;
    const put = (next: Setting[] | null) => {
        shown = next;
        setList(next);
    };
    const mark = (key: string, on: boolean) => {
        busy = new Set(busy);
        if (on) busy.add(key);
        else busy.delete(key);
        setSaving(busy);
    };

    const load = async () => {
        const mine = ++round;
        setFailure(null);
        try {
            const answer = await get<Setting[]>('/me/notification-settings');
            if (mine === round) put(shown ? mergeSaved(shown, answer, (k) => busy.has(k)) : answer);
        } catch (e) {
            if (mine === round && !shown) setFailure(e);
        }
    };
    // The settings are the acting profile's: read again for another one, not each time `/me` is asked again, as after
    // the email switches above and whenever the site's settings are saved.
    let whose: string | null = null;
    createEffect(
        () => me()?.active_profile_id ?? null,
        (profile) => {
            if (!profile || profile === whose) return;
            whose = profile;
            put(null);
            void load();
        },
    );

    const toggle = async (kind: string, channel: Channel, box: HTMLInputElement) => {
        const enabled = box.checked;
        const key = cellKey(kind, channel);
        const before = shown && cellOf(shown, kind, channel);
        // Still saving: the box goes back to what is shown, and the press is dropped.
        if (!shown || !before || busy.has(key)) {
            box.checked = !enabled;
            return;
        }
        mark(key, true);
        put(withCell(shown, kind, channel, { ...before, enabled, chosen: true }));
        try {
            const answer = await send<Setting[]>('PUT', '/me/notification-settings', { changes: [{ kind, channel, enabled }] });
            mark(key, false);
            if (shown) put(mergeSaved(shown, answer, (k) => busy.has(k)));
        } catch (e) {
            mark(key, false);
            if (shown) put(withCell(shown, kind, channel, before));
            box.checked = before.enabled;
            const text = problemText(e);
            if (text) notify({ title: text, kind: 'error' });
        }
    };

    const setEmail = async (name: EmailSwitch, box: HTMLInputElement) => {
        const value = box.checked;
        if (busy.has(name)) {
            box.checked = !value;
            return;
        }
        mark(name, true);
        try {
            await send<Schemas['Account']>('PATCH', '/me', { [name]: value });
            await loadMe();
            // Whether email goes out for each kind follows the account's switch.
            if (name === 'email_notifications') await load();
        } catch (e) {
            // Not saved: the box as the account has it.
            box.checked = !value;
            const text = problemText(e);
            if (text) notify({ title: text, kind: 'error' });
        } finally {
            mark(name, false);
        }
    };

    const account = () => me()?.account;
    const columns = () => offered(list() ?? []);
    const emailOff = () => !!account() && !account()!.email_notifications;
    const pushOff = () => columns().includes('push') && !(list() ?? []).some((s) => s.channels.some((c) => c.channel === 'push' && c.reachable));
    const off = (c: Channel) => (c === 'email' && emailOff()) || (c === 'push' && pushOff());
    const kindName = (kind: string) => (has(labelKey(kind)) ? t(labelKey(kind)) : kind);
    const groupName = (group: string) => (has(`notify.group.${group}`) ? t(`notify.group.${group}`) : group);

    return (
        <div class="settings-body" data-ui="notification-settings">
            <div class="actions start">
                <a class="button small" href="/notifications">
                    {t('page.notifications')}
                </a>
            </div>
            <Show when={account()}>
                {(a) => (
                    <section class="card">
                        <h2>{t('notify.settings.emails')}</h2>
                        <div class="note-switches">
                            <For each={EMAILS}>
                                {(name) => (
                                    <label>
                                        <span>{t(`notify.settings.${name}`)}</span>
                                        <input
                                            type="checkbox"
                                            role="switch"
                                            class="note-switch"
                                            data-ui={`setting-${name}`}
                                            checked={a()[name]}
                                            aria-busy={saving().has(name) ? 'true' : undefined}
                                            onChange={(e) => void setEmail(name, e.currentTarget)}
                                        />
                                    </label>
                                )}
                            </For>
                        </div>
                        <Show when={!a().email_verified}>
                            <p class="muted small">{t('notify.settings.email_unconfirmed')}</p>
                        </Show>
                    </section>
                )}
            </Show>
            <Switch>
                <Match when={list()}>
                    {(settings) => (
                        <>
                            <For each={groupsOf(settings())}>
                                {(group) => (
                                    <section class="card">
                                        <table class="note-settings" data-ui="notification-settings-group" data-group={group}>
                                            <caption>{groupName(group)}</caption>
                                            <thead>
                                                <tr>
                                                    <th scope="col">
                                                        <span class="visually-hidden">{t('web.notifications.settings.kind')}</span>
                                                    </th>
                                                    <For each={columns()}>
                                                        {(c) => (
                                                            <th scope="col" id={`note-col-${group}-${c}`}>
                                                                {t(`notify.channel.${c}`)}
                                                            </th>
                                                        )}
                                                    </For>
                                                </tr>
                                            </thead>
                                            <tbody>
                                                <For each={settings().filter((s) => s.group === group)} keyed={(s) => s.kind}>
                                                    {(s) => (
                                                        <tr>
                                                            <th scope="row" id={`note-kind-${s().kind}`}>
                                                                {kindName(s().kind)}
                                                            </th>
                                                            <For each={columns()}>
                                                                {(c) => {
                                                                    const cell = () => s().channels.find((x) => x.channel === c);
                                                                    return (
                                                                        <td>
                                                                            <Show when={cell()}>
                                                                                {(setting) => (
                                                                                    <input
                                                                                        type="checkbox"
                                                                                        role="switch"
                                                                                        class="note-switch"
                                                                                        data-ui="notification-switch"
                                                                                        data-kind={s().kind}
                                                                                        data-channel={c}
                                                                                        aria-labelledby={`note-kind-${s().kind} note-col-${group}-${c}`}
                                                                                        aria-describedby={off(c) ? `note-off-${c}` : undefined}
                                                                                        aria-busy={saving().has(cellKey(s().kind, c)) ? 'true' : undefined}
                                                                                        checked={setting().enabled}
                                                                                        disabled={off(c)}
                                                                                        onChange={(e) => void toggle(s().kind, c, e.currentTarget)}
                                                                                    />
                                                                                )}
                                                                            </Show>
                                                                        </td>
                                                                    );
                                                                }}
                                                            </For>
                                                        </tr>
                                                    )}
                                                </For>
                                            </tbody>
                                        </table>
                                    </section>
                                )}
                            </For>
                            <Show when={emailOff()}>
                                <p class="muted small" id="note-off-email">
                                    {t('notify.settings.email_off')}
                                </p>
                            </Show>
                            <Show when={pushOff()}>
                                <p class="muted small" id="note-off-push">
                                    {t('notify.settings.push_none')}
                                </p>
                            </Show>
                        </>
                    )}
                </Match>
                <Match when={failure()}>
                    <div class="card">
                        <p class="form-error" role="alert">
                            {problemText(failure())}
                        </p>
                        <button type="button" class="button" onClick={() => void load()}>
                            {t('web.retry')}
                        </button>
                    </div>
                </Match>
                <Match when={true}>
                    <Wait class="card" />
                </Match>
            </Switch>
        </div>
    );
}
