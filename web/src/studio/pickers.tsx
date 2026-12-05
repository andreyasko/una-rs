/**
 * Fields the layout editors share (pages.tsx, menus.tsx): a text field
 * over a value the screen keeps, who may see something (the roles as
 * checkboxes, or their keys typed when una-rs won't list roles to the
 * viewer), the screens something is hidden on, and its platforms.
 */
import { createEffect, createMemo, createUniqueId, For, Show, untrack } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../app/api';
import { has, t } from '../app/i18n';
import { me } from '../app/session';
import { may } from './access';
import { load } from './load';

type Screen = Schemas['Screen'];
type Platform = Schemas['Platform'];
type Role = Schemas['RoleInfo'];

export const SCREENS: Screen[] = ['phone', 'tablet', 'desktop', 'mobile-app'];
export const PLATFORMS: Platform[] = ['web', 'native'];

/** A page's or an item's words: the catalog's when it names a key, else as typed. */
export const worded = (text: string, key: string | null | undefined) => (key && has(key) ? t(key) : text);
/** The roles the viewer may list, for "who may see": null when una-rs won't list them to this viewer. */
export function useRoles() {
    return may(me(), 'listRoles') ? load(() => get<Role[]>('/admin/roles')) : null;
}

/** A text field drawn from a value the screen keeps (not a form's). */
export function PlainField(props: { label: string; help?: string; value: string; error?: string | null; readonly?: boolean; onInput: (v: string) => void; ui?: string; multiline?: boolean; type?: string }): JSX.Element {
    const id = `p-${createUniqueId()}`;
    const value = createMemo(() => props.value);
    const initial = untrack(value);
    let el: HTMLInputElement | HTMLTextAreaElement | undefined;
    // What was typed is the screen's value already; only a value set from elsewhere (Undo) is written back.
    createEffect(value, (next) => {
        if (el && el.value !== next) el.value = next;
    });
    const described = () => [props.help ? `${id}-help` : '', props.error ? `${id}-error` : ''].filter(Boolean).join(' ') || undefined;
    const attrs = () => ({
        id,
        class: 'ui-input',
        readonly: props.readonly,
        'aria-invalid': props.error ? ('true' as const) : undefined,
        'aria-describedby': described(),
        'data-ui': props.ui,
    });
    return (
        <div class="ui-field" data-field={props.ui}>
            <label class="ui-label" for={id}>
                {props.label}
            </label>
            <Show
                when={props.multiline}
                fallback={<input {...attrs()} type={props.type ?? 'text'} ref={(x: HTMLInputElement) => ((el = x), (x.value = initial))} onInput={(e) => props.onInput(e.currentTarget.value)} />}
            >
                <textarea {...attrs()} rows={4} ref={(x: HTMLTextAreaElement) => ((el = x), (x.value = initial))} onInput={(e) => props.onInput(e.currentTarget.value)} />
            </Show>
            <Show when={props.help}>
                <span class="ui-help" id={`${id}-help`}>
                    {props.help}
                </span>
            </Show>
            <Show when={props.error}>
                <span class="field-error" id={`${id}-error`} data-ui="field-error">
                    {props.error}
                </span>
            </Show>
        </div>
    );
}

/** Who may see something: every role, or the ones checked; a text field when una-rs won't list roles to this viewer. */
export function RolePicker(props: { label: string; roles: ReturnType<typeof useRoles>; value: string[] | null; onChange: (v: string[] | null) => void; error?: string | null; ui: string }): JSX.Element {
    const list = () => [...(props.roles?.data() ?? [])].sort((a, b) => a.position - b.position);
    const toggle = (role: string, on: boolean) => {
        const next = new Set(props.value ?? []);
        if (on) next.add(role);
        else next.delete(role);
        props.onChange(next.size ? [...next] : null);
    };
    return (
        <fieldset class="setting-group" data-ui={props.ui}>
            <legend>{props.label}</legend>
            <Show
                when={props.roles}
                fallback={
                    <PlainField
                        label={t('web.studio.pages.role_keys')}
                        help={t('web.studio.pages.role_keys_help')}
                        value={(props.value ?? []).join(', ')}
                        error={props.error}
                        onInput={(v) => {
                            const keys = v.split(',').map((x) => x.trim()).filter(Boolean);
                            props.onChange(keys.length ? keys : null);
                        }}
                    />
                }
            >
                <p class="ui-help">{props.value?.length ? t('web.studio.pages.only_these') : t('web.studio.pages.everyone_now')}</p>
                <div class="checks">
                    <For each={list()}>
                        {(r) => (
                            <label class="check">
                                <input type="checkbox" checked={!!props.value?.includes(r.key)} onChange={(e) => toggle(r.key, e.currentTarget.checked)} data-role={r.key} />
                                {r.title}
                            </label>
                        )}
                    </For>
                </div>
                <Show when={props.error}>
                    <span class="field-error" data-ui="field-error">
                        {props.error}
                    </span>
                </Show>
            </Show>
        </fieldset>
    );
}

/** Screens something is hidden on, as checkboxes. */
export function ScreenPicker(props: { label: string; value: Screen[]; onChange: (v: Screen[]) => void; ui?: string }): JSX.Element {
    return (
        <fieldset class="setting-group" data-ui={props.ui}>
            <legend>{props.label}</legend>
            <div class="checks">
                <For each={SCREENS}>
                    {(s) => (
                        <label class="check">
                            <input type="checkbox" checked={props.value.includes(s)} data-screen={s} onChange={(e) => props.onChange(e.currentTarget.checked ? [...props.value, s] : props.value.filter((x) => x !== s))} />
                            {t(`web.studio.pages.screen.${s}`)}
                        </label>
                    )}
                </For>
            </div>
        </fieldset>
    );
}

/**
 * Platforms something shows on: both is every platform (null). The last
 * one checked can't be unchecked, since una-rs reads none as every
 * platform: something shown nowhere is switched off with Shown instead,
 * which the help line says.
 */
export function PlatformPicker(props: { value: Platform[] | null | undefined; onChange: (v: Platform[] | null) => void }): JSX.Element {
    const id = `pl-${createUniqueId()}`;
    const on = (p: Platform) => !props.value || props.value.includes(p);
    const last = (p: Platform) => on(p) && PLATFORMS.filter(on).length === 1;
    return (
        <fieldset class="setting-group" aria-describedby={`${id}-help`}>
            <legend>{t('web.studio.pages.platforms')}</legend>
            <div class="checks">
                <For each={PLATFORMS}>
                    {(p) => (
                        <label class="check">
                            <input
                                type="checkbox"
                                checked={on(p)}
                                disabled={last(p)}
                                data-platform={p}
                                onChange={(e) => {
                                    const next = PLATFORMS.filter((x) => (x === p ? e.currentTarget.checked : on(x)));
                                    if (next.length === 0) return void (e.currentTarget.checked = true);
                                    props.onChange(next.length === PLATFORMS.length ? null : next);
                                }}
                            />
                            {t(`web.studio.pages.platform.${p}`)}
                        </label>
                    )}
                </For>
            </div>
            <span class="ui-help" id={`${id}-help`}>
                {t('web.studio.pages.platforms_help')}
            </span>
        </fieldset>
    );
}

