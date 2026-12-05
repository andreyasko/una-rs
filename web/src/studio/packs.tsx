/**
 * Studio > Modules > App packs tab (`listAppPackRecipes`, `listAppPacks`,
 * `createAppPackDraft`, `installAppPack`, `discardAppPackDraft`,
 * `setAppPackDisabled`): declarative bundles of zero-DDL runtime types and
 * budgeted signals installed atomically by SHA-256 digest.
 */
import { createSignal, For, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../app/api';
import { catalog, t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { onFrame } from '../app/realtime';
import { send } from '../app/send';
import { me } from '../app/session';
import { ChoiceControl } from '../ui/form-controls';
import { may } from './access';
import { FormDialog } from './dialogs';
import { load, ProblemNote, Waiting, when } from './load';

type AppPackInfo = Schemas['AppPackInfo'];
type AppPackRecipe = Schemas['AppPackRecipe'];
type Page = { items: AppPackInfo[]; next_cursor?: string | null };

const STATUSES = ['installed', 'draft', 'superseded', 'discarded'] as const;
type PackStatus = (typeof STATUSES)[number];

type ConfirmAction =
    | { kind: 'install'; pack: AppPackInfo }
    | { kind: 'discard'; pack: AppPackInfo };

function statusChip(status: string): string {
    if (status === 'installed') return 'chip accent';
    if (status === 'discarded') return 'chip warn';
    return 'chip';
}

function shortDigest(digest: string): string {
    return digest.length > 16 ? `${digest.slice(0, 12)}…` : digest;
}

export function AppPacks(): JSX.Element {
    const recipes = load(() => get<AppPackRecipe[]>('/admin/packs/recipes'));
    const [items, setItems] = createSignal<AppPackInfo[]>([]);
    const [next, setNext] = createSignal<string | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [loaded, setLoaded] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [statusFilter, setStatusFilter] = createSignal<'' | PackStatus>('');
    const [stagingKey, setStagingKey] = createSignal<string | null>(null);
    const [confirming, setConfirming] = createSignal<ConfirmAction | null>(null);
    const [acting, setActing] = createSignal(false);
    const [dialogError, setDialogError] = createSignal<unknown>(null);

    const locale = () => catalog()?.locale ?? 'en';
    const canDraft = () => may(me(), 'createAppPackDraft');
    const canInstall = () => may(me(), 'installAppPack');
    const canDiscard = () => may(me(), 'discardAppPackDraft');
    const canToggle = () => may(me(), 'setAppPackDisabled');

    let listSeq = 0;

    const statusLabel = (status: string) =>
        STATUSES.includes(status as PackStatus) ? t(`web.studio.packs.status.${status}`) : status;

    const fetchPage = async (status: '' | PackStatus, more: boolean) => {
        const ask = ++listSeq;
        setBusy(true);
        setError(null);
        try {
            const p = new URLSearchParams();
            p.set('limit', '50');
            if (status) p.set('status', status);
            if (more && next()) p.set('cursor', next()!);
            const page = await get<Page>(`/admin/packs?${p}`);
            if (ask !== listSeq) return;
            setItems(more ? [...items(), ...page.items] : page.items);
            setNext(page.next_cursor ?? null);
            setLoaded(true);
        } catch (e) {
            if (ask === listSeq) setError(e);
        } finally {
            if (ask === listSeq) setBusy(false);
        }
    };

    queueMicrotask(() => void fetchPage(statusFilter(), false));

    const stopRealtime = onFrame((frame) => {
        if (frame.type === 'config.changed') {
            void fetchPage(statusFilter(), false);
        }
    });
    onCleanup(stopRealtime);

    const stageRecipe = async (recipe: AppPackRecipe) => {
        if (stagingKey() !== null) return;
        setStagingKey(recipe.pack_key);
        try {
            await send<AppPackInfo>('POST', '/admin/packs', {
                pack_key: recipe.pack_key,
                label_en: recipe.label_en,
                label_ru: recipe.label_ru,
                description_en: recipe.description_en,
                description_ru: recipe.description_ru,
                manifest: recipe.manifest,
            });
            notify({ title: t('web.studio.packs.draft_created'), kind: 'success' });
            await fetchPage(statusFilter(), false);
        } catch (e) {
            const msg = problemText(e);
            if (msg) notify({ title: msg, kind: 'error' });
        } finally {
            setStagingKey(null);
        }
    };

    const runConfirm = async () => {
        const action = confirming();
        if (!action || acting()) return;
        setActing(true);
        setDialogError(null);
        try {
            if (action.kind === 'install') {
                await send<AppPackInfo>(
                    'POST',
                    `/admin/packs/${encodeURIComponent(action.pack.id)}/install`,
                    { digest: action.pack.digest },
                );
                notify({ title: t('web.studio.packs.installed'), kind: 'success' });
            } else {
                await send<AppPackInfo>(
                    'POST',
                    `/admin/packs/${encodeURIComponent(action.pack.id)}/discard`,
                    {},
                );
                notify({ title: t('web.studio.packs.discarded'), kind: 'success' });
            }
            setConfirming(null);
            await fetchPage(statusFilter(), false);
        } catch (e) {
            setDialogError(e);
        } finally {
            setActing(false);
        }
    };

    const toggleDisabled = async (pack: AppPackInfo) => {
        if (acting()) return;
        setActing(true);
        try {
            await send<AppPackInfo>(
                'PUT',
                `/admin/packs/${encodeURIComponent(pack.pack_key)}/disabled`,
                { disabled: !pack.disabled },
            );
            notify({
                title: pack.disabled
                    ? t('web.studio.packs.enabled_done')
                    : t('web.studio.packs.disabled_done'),
                kind: 'success',
            });
            await fetchPage(statusFilter(), false);
        } catch (e) {
            const msg = problemText(e);
            if (msg) notify({ title: msg, kind: 'error' });
        } finally {
            setActing(false);
        }
    };

    return (
        <div class="stack" data-ui="studio-app-packs">
            <div class="row-between">
                <div>
                    <h2 class="card-title">{t('web.studio.packs.title')}</h2>
                    <p class="muted">{t('web.studio.packs.about')}</p>
                </div>
                <div class="actions">
                    <button
                        type="button"
                        class="button small"
                        data-ui="packs-refresh"
                        onClick={() => void fetchPage(statusFilter(), false)}
                    >
                        {t('web.studio.packs.refresh')}
                    </button>
                </div>
            </div>

            <div class="stack">
                <h3 class="type-section-title">{t('web.studio.packs.recipes_heading')}</h3>
                <Waiting loaded={recipes}>
                    <ul class="audit-list" data-ui="pack-recipes">
                        <For each={recipes.data() ?? []}>
                            {(r) => (
                                <li
                                    class="audit-item"
                                    data-ui="pack-recipe"
                                    data-pack-key={r.pack_key}
                                >
                                    <div class="row-between">
                                        <div class="stack">
                                            <div class="chips">
                                                <code class="chip">{r.pack_key}</code>
                                                <span class="chip">
                                                    {t('web.studio.packs.type_count', {
                                                        count: r.manifest.types?.length ?? 0,
                                                    })}
                                                </span>
                                                <span class="chip">
                                                    {t('web.studio.packs.signal_count', {
                                                        count: r.manifest.signals?.length ?? 0,
                                                    })}
                                                </span>
                                            </div>
                                            <strong>
                                                {locale() === 'ru' ? r.label_ru : r.label_en}
                                            </strong>
                                            <p class="muted">
                                                {locale() === 'ru'
                                                    ? r.description_ru
                                                    : r.description_en}
                                            </p>
                                        </div>
                                        <Show when={canDraft()}>
                                            <div class="actions">
                                                <button
                                                    type="button"
                                                    class="button primary small"
                                                    data-ui="pack-stage-recipe"
                                                    data-pack-key={r.pack_key}
                                                    aria-disabled={
                                                        stagingKey() !== null ? 'true' : undefined
                                                    }
                                                    onClick={() => void stageRecipe(r)}
                                                >
                                                    {t('web.studio.packs.stage_recipe')}
                                                </button>
                                            </div>
                                        </Show>
                                    </div>
                                </li>
                            )}
                        </For>
                    </ul>
                </Waiting>
            </div>

            <div class="stack">
                <div class="row-between">
                    <h3 class="type-section-title">{t('web.studio.packs.history_heading')}</h3>
                    <ChoiceControl
                        id="packs-status"
                        ui="packs-status"
                        label={t('web.studio.packs.filter_status')}
                        choices={[
                            { value: '', label: t('web.studio.packs.all_statuses') },
                            ...STATUSES.map((s) => ({ value: s, label: statusLabel(s) })),
                        ]}
                        value={statusFilter()}
                        onChange={(v) => {
                            const nextStatus = (v || '') as '' | PackStatus;
                            setStatusFilter(nextStatus);
                            void fetchPage(nextStatus, false);
                        }}
                    />
                </div>

                <ProblemNote error={error()} ui="packs-error" />

                <Show
                    when={!loaded() || items().length > 0}
                    fallback={
                        <p class="muted" data-ui="packs-empty">
                            {t('web.studio.packs.empty')}
                        </p>
                    }
                >
                    <ul class="audit-list">
                        <For each={items()}>
                            {(p) => (
                                <li
                                    class="audit-item"
                                    data-ui="pack-row"
                                    data-pack-key={p.pack_key}
                                    data-status={p.status}
                                    data-disabled={p.disabled ? 'true' : 'false'}
                                >
                                    <div class="row-between">
                                        <div class="stack">
                                            <div class="chips">
                                                <span class={statusChip(p.status)}>
                                                    {p.version > 0
                                                        ? `v${p.version} · ${statusLabel(p.status)}`
                                                        : statusLabel(p.status)}
                                                </span>
                                                <Show when={p.disabled}>
                                                    <span class="chip warn">
                                                        {t('web.studio.packs.disabled_badge')}
                                                    </span>
                                                </Show>
                                                <code class="chip">{p.pack_key}</code>
                                                <span class="chip">
                                                    {t('web.studio.packs.type_count', {
                                                        count: p.manifest.types?.length ?? 0,
                                                    })}
                                                </span>
                                                <span class="chip">
                                                    {t('web.studio.packs.signal_count', {
                                                        count: p.manifest.signals?.length ?? 0,
                                                    })}
                                                </span>
                                            </div>
                                            <strong>
                                                {locale() === 'ru' ? p.label_ru : p.label_en}
                                            </strong>
                                            <Show
                                                when={
                                                    (locale() === 'ru'
                                                        ? p.description_ru
                                                        : p.description_en
                                                    ).length > 0
                                                }
                                            >
                                                <p class="muted">
                                                    {locale() === 'ru'
                                                        ? p.description_ru
                                                        : p.description_en}
                                                </p>
                                            </Show>
                                            <Show
                                                when={
                                                    (p.manifest.types?.length ?? 0) > 0 ||
                                                    (p.manifest.signals?.length ?? 0) > 0
                                                }
                                            >
                                                <div class="chips">
                                                    <For each={p.manifest.types ?? []}>
                                                        {(ty) => (
                                                            <span class="chip">
                                                                {t('web.studio.packs.type_chip', {
                                                                    key: ty.type_key,
                                                                })}
                                                            </span>
                                                        )}
                                                    </For>
                                                    <For each={p.manifest.signals ?? []}>
                                                        {(sig) => (
                                                            <span class="chip">
                                                                {t('web.studio.packs.signal_chip', {
                                                                    key: sig.signal_key,
                                                                })}
                                                            </span>
                                                        )}
                                                    </For>
                                                </div>
                                            </Show>
                                            <span class="muted">
                                                {when(p.installed_at ?? p.created_at, locale())} ·{' '}
                                                <code class="rev-digest" title={p.digest}>
                                                    {shortDigest(p.digest)}
                                                </code>
                                            </span>
                                        </div>
                                        <div class="actions">
                                            <Show when={p.status === 'draft' && canInstall()}>
                                                <button
                                                    type="button"
                                                    class="button primary small"
                                                    data-ui="pack-install"
                                                    onClick={() => {
                                                        setDialogError(null);
                                                        setConfirming({ kind: 'install', pack: p });
                                                    }}
                                                >
                                                    {t('web.studio.packs.install')}
                                                </button>
                                            </Show>
                                            <Show when={p.status === 'draft' && canDiscard()}>
                                                <button
                                                    type="button"
                                                    class="button small"
                                                    data-ui="pack-discard"
                                                    onClick={() => {
                                                        setDialogError(null);
                                                        setConfirming({ kind: 'discard', pack: p });
                                                    }}
                                                >
                                                    {t('web.studio.packs.discard')}
                                                </button>
                                            </Show>
                                            <Show when={p.status === 'installed' && canToggle()}>
                                                <button
                                                    type="button"
                                                    class="button small"
                                                    data-ui="pack-toggle-disabled"
                                                    aria-disabled={acting() ? 'true' : undefined}
                                                    onClick={() => void toggleDisabled(p)}
                                                >
                                                    {p.disabled
                                                        ? t('web.studio.packs.enable')
                                                        : t('web.studio.packs.disable')}
                                                </button>
                                            </Show>
                                        </div>
                                    </div>
                                </li>
                            )}
                        </For>
                    </ul>
                </Show>

                <Show when={next() !== null}>
                    <div class="actions">
                        <button
                            type="button"
                            class="button small"
                            data-ui="packs-more"
                            aria-disabled={busy() ? 'true' : undefined}
                            onClick={() => void fetchPage(statusFilter(), true)}
                        >
                            {t('web.studio.packs.more')}
                        </button>
                    </div>
                </Show>
            </div>

            <FormDialog
                open={confirming() !== null}
                title={
                    confirming()?.kind === 'install'
                        ? t('web.studio.packs.install_title')
                        : t('web.studio.packs.discard_title')
                }
                description={
                    confirming()?.kind === 'install'
                        ? t('web.studio.packs.install_confirm', {
                              key: confirming()?.pack.pack_key ?? '',
                          })
                        : t('web.studio.packs.discard_confirm', {
                              key: confirming()?.pack.pack_key ?? '',
                          })
                }
                submit={
                    confirming()?.kind === 'install'
                        ? t('web.studio.packs.install')
                        : t('web.studio.packs.discard')
                }
                danger={confirming()?.kind === 'discard'}
                busy={acting()}
                error={dialogError()}
                ui="pack-confirm-dialog"
                onClose={() => setConfirming(null)}
                onSubmit={() => void runConfirm()}
            >
                <Show when={confirming()?.kind === 'install'}>
                    <div class="stack">
                        <span class="ui-label">{t('web.studio.packs.digest_label')}</span>
                        <code class="rev-digest">{confirming()?.pack.digest ?? ''}</code>
                    </div>
                </Show>
            </FormDialog>
        </div>
    );
}
