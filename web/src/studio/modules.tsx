/**
 * Studio > Modules (any Studio part lists them, `listModules`): what the
 * server is built with, and what each module brings, from the routes that
 * say so, each asked only when the viewer may:
 *
 * - its version, whether it is core, and whether it is on; switched on
 *   and off with `studio.apps` (`setModule`), refused by una-rs with its
 *   reason (`required_by`, `missing_dependency`, `core_module`) and said
 *   before trying: what it needs, and what needs it;
 * - its settings groups (`listSettings`), each a link into Configuration;
 * - its block types (`listBlockTypes`), its permissions
 *   (`listPermissions`) and how many message keys it words
 *   (`listMessageKeyModules`), each a count linking to its area.
 *
 * A filter narrows the list by name, and "only what is off" by state.
 */
import { createMemo, createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas, type SettingsGroupInfo } from '../app/api';
import { send } from '../app/send';
import { has, t } from '../app/i18n';
import { notify } from '../app/notify';
import { me } from '../app/session';
import { Tabs } from '../ui/tabs';
import { may } from './access';
import { humanize, load, ProblemNote, Waiting, type Loaded } from './load';
import { AppPacks } from './packs';
import { DeclaredSignals } from './signals';

type Module = Schemas['ModuleState'];

const optional = <T,>(open: boolean, fetch: () => Promise<T>): Loaded<T> | null => (open ? load(fetch) : null);
export const moduleTitle = (name: string) => (has(`web.studio.module.${name}`) ? t(`web.studio.module.${name}`) : humanize(name));
const groupTitle = (key: string) => (has(`settings.${key}`) ? t(`settings.${key}`) : humanize(key));

export function Modules(): JSX.Element {
    const viewer = me();
    const extraTabs = [
        ...(may(viewer, 'listAppPacks')
            ? [
                  {
                      value: 'packs',
                      label: t('web.studio.modules.tab.packs'),
                      panel: () => <AppPacks />,
                  },
              ]
            : []),
        ...(may(viewer, 'listDeclaredSignals')
            ? [
                  {
                      value: 'signals',
                      label: t('web.studio.modules.tab.signals'),
                      panel: () => <DeclaredSignals />,
                  },
              ]
            : []),
    ];
    if (extraTabs.length === 0) {
        return (
            <section class="card" data-ui="modules">
                <ModulesList />
            </section>
        );
    }
    const tabs = [
        {
            value: 'modules',
            label: t('web.studio.modules.tab.modules'),
            panel: () => (
                <section data-ui="modules">
                    <ModulesList />
                </section>
            ),
        },
        ...extraTabs,
    ];
    return (
        <div class="card" data-ui="studio-modules">
            <Tabs label={t('web.studio.area.modules')} tabs={tabs} />
        </div>
    );
}

function ModulesList(): JSX.Element {
    const modules = load(() => get<Module[]>('/admin/modules'));
    const viewer = me();
    const settings = optional(may(viewer, 'listSettings'), () => get<SettingsGroupInfo[]>('/admin/settings'));
    const blocks = optional(may(viewer, 'listBlockTypes'), () => get<Schemas['BlockType'][]>('/admin/layout/blocks'));
    const permissions = optional(may(viewer, 'listPermissions'), () => get<Schemas['PermissionInfo'][]>('/admin/permissions'));
    const keys = optional(may(viewer, 'listMessageKeyModules'), () => get<Schemas['ModuleKeys'][]>('/admin/i18n/modules'));
    const [filter, setFilter] = createSignal('');
    const [offOnly, setOffOnly] = createSignal(false);
    const [busy, setBusy] = createSignal<string | null>(null);
    const [error, setError] = createSignal<{ module: string; error: unknown } | null>(null);
    const canSwitch = () => may(me(), 'setModule');
    const all = () => modules.data() ?? [];
    const byName = createMemo(() => new Map(all().map((m) => [m.name, m])));
    const neededBy = (name: string) => all().filter((m) => m.depends_on.includes(name));
    const shown = createMemo(() => {
        const q = filter().trim().toLowerCase();
        return [...all()]
            .sort((a, b) => Number(b.core) - Number(a.core) || moduleTitle(a.name).localeCompare(moduleTitle(b.name)))
            .filter((m) => (!offOnly() || !m.enabled) && (!q || m.name.includes(q) || moduleTitle(m.name).toLowerCase().includes(q)));
    });
    const count = <T,>(list: Loaded<T[]> | null, of: (x: T) => string, name: string) => (list?.data() ? list.data()!.filter((x) => of(x) === name).length : null);
    const toggle = async (m: Module) => {
        if (busy()) return;
        setBusy(m.name);
        setError(null);
        try {
            await send('PUT', `/admin/modules/${encodeURIComponent(m.name)}`, { enabled: !m.enabled });
            await modules.reload();
            notify({ title: t(m.enabled ? 'web.studio.modules.now_off' : 'web.studio.modules.now_on', { module: moduleTitle(m.name) }), kind: 'success' });
            requestAnimationFrame(() => document.querySelector<HTMLElement>(`[data-module="${CSS.escape(m.name)}"] [data-ui="module-toggle"]`)?.focus());
        } catch (e) {
            setError({ module: m.name, error: e });
        } finally {
            setBusy(null);
        }
    };
    return (
        <Waiting loaded={modules}>
            <div class="stack">
                <div class="toolbar">
                    <label class="ui-field grow">
                        <span class="ui-label">{t('web.studio.modules.filter')}</span>
                        <input class="ui-input small" type="search" value={filter()} onInput={(e) => setFilter(e.currentTarget.value)} data-ui="modules-filter" />
                    </label>
                    <label class="ui-field inline">
                        <input type="checkbox" role="switch" class="ui-switch" checked={offOnly()} onChange={(e) => setOffOnly(e.currentTarget.checked)} data-ui="modules-off-only" />
                        <span class="ui-label">{t('web.studio.modules.off_only')}</span>
                    </label>
                </div>
                <p class="muted">{canSwitch() ? t('web.studio.modules.how') : t('web.studio.modules.how_read_only')}</p>
                <p class="muted" role="status" data-ui="modules-count">
                    {t('web.studio.modules.count', { count: shown().length, on: all().filter((m) => m.enabled).length, total: all().length })}
                </p>
                <ul class="module-list">
                    <For each={shown()}>
                        {(m) => {
                            const groups = () => (settings?.data() ?? []).filter((g) => g.module === m.name);
                            const blockCount = () => count(blocks, (b) => b.module, m.name);
                            const permissionCount = () => count(permissions, (p) => p.module, m.name);
                            const keyCount = () => keys?.data()?.find((k) => k.module === m.name)?.keys ?? null;
                            const missing = () => m.depends_on.filter((d) => !byName().get(d)?.enabled);
                            const needing = () => neededBy(m.name).filter((x) => x.enabled);
                            return (
                                <li class="module card" data-ui="module" data-module={m.name} data-enabled={m.enabled ? 'true' : 'false'}>
                                    <div class="module-head">
                                        <h2 class="module-name">{moduleTitle(m.name)}</h2>
                                        <code class="muted">{m.name}</code>
                                        <span class="chip">{t('web.studio.modules.version', { version: m.version })}</span>
                                        <Show when={m.core}>
                                            <span class="chip">{t('web.studio.modules.core')}</span>
                                        </Show>
                                        <span class={`chip${m.enabled ? '' : ' warn'}`} data-ui="module-state">
                                            {m.enabled ? t('web.studio.modules.on') : t('web.studio.modules.off')}
                                        </span>
                                        <Show when={canSwitch() && !m.core}>
                                            <button
                                                type="button"
                                                class="button small grow-start"
                                                data-ui="module-toggle"
                                                aria-disabled={busy() !== null || (!m.enabled && missing().length > 0) || (m.enabled && needing().length > 0) ? 'true' : undefined}
                                                aria-describedby={`why-${m.name}`}
                                                onClick={() => {
                                                    if ((!m.enabled && missing().length > 0) || (m.enabled && needing().length > 0)) return;
                                                    void toggle(m);
                                                }}
                                            >
                                                {m.enabled ? t('web.studio.modules.switch_off', { module: moduleTitle(m.name) }) : t('web.studio.modules.switch_on', { module: moduleTitle(m.name) })}
                                            </button>
                                        </Show>
                                    </div>
                                    <p class="muted" id={`why-${m.name}`}>
                                        <Show when={m.core}>{t('web.studio.modules.core_about')} </Show>
                                        <Show when={m.depends_on.length > 0}>{t('web.studio.modules.needs', { modules: m.depends_on.map(moduleTitle).join(', ') })} </Show>
                                        <Show when={neededBy(m.name).length > 0}>{t('web.studio.modules.needed_by', { modules: neededBy(m.name).map((x) => moduleTitle(x.name)).join(', ') })} </Show>
                                        <Show when={!m.enabled && missing().length > 0}>{t('web.studio.modules.switch_on_first', { modules: missing().map(moduleTitle).join(', ') })} </Show>
                                        <Show when={m.enabled && needing().length > 0 && !m.core}>{t('web.studio.modules.switch_off_first', { modules: needing().map((x) => moduleTitle(x.name)).join(', ') })}</Show>
                                    </p>
                                    <Show when={error()?.module === m.name}>
                                        <ProblemNote error={error()!.error} ui="module-error" />
                                    </Show>
                                    <dl class="module-facts">
                                        <Show when={settings}>
                                            <dt>{t('web.studio.modules.settings')}</dt>
                                            <dd>
                                                <Show when={groups().length > 0} fallback={<span class="muted">{t('web.studio.accounts.none')}</span>}>
                                                    <ul class="chips">
                                                        <For each={groups()}>
                                                            {(g) => (
                                                                <li>
                                                                    <a class="chip" href={`/studio/settings/${g.key}`} data-ui="module-settings">
                                                                        {groupTitle(g.key)}
                                                                    </a>
                                                                </li>
                                                            )}
                                                        </For>
                                                    </ul>
                                                </Show>
                                            </dd>
                                        </Show>
                                        <Show when={blockCount() !== null}>
                                            <dt>{t('web.studio.modules.blocks')}</dt>
                                            <dd>{t('web.studio.modules.block_count', { count: blockCount()! })}</dd>
                                        </Show>
                                        <Show when={permissionCount() !== null}>
                                            <dt>{t('web.studio.modules.permissions')}</dt>
                                            <dd>
                                                <a href="/studio/permissions">{t('web.studio.modules.permission_count', { count: permissionCount()! })}</a>
                                            </dd>
                                        </Show>
                                        <Show when={keyCount() !== null}>
                                            <dt>{t('web.studio.modules.words')}</dt>
                                            <dd>
                                                <a href="/studio/languages">{t('web.studio.modules.key_count', { count: keyCount()! })}</a>
                                            </dd>
                                        </Show>
                                    </dl>
                                </li>
                            );
                        }}
                    </For>
                </ul>
            </div>
        </Waiting>
    );
}

