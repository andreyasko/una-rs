/**
 * The Display menu of a list's views (`views.tsx`), loaded when it is first pressed: a popover of the list's facets (its
 * order, then its filters), every facet a row of chips. A chip shows the list with that value at once; the popover stays open, so
 * several can be changed in a row. While the list shows more than its view's own, the menu's foot resets it and keeps
 * it: as the member's own view it is, as the section's tab for everyone (an admin), or as a new view.
 */
import { createEffect, createSignal, For, merge, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { copyLink } from '../app/copy';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { navigate } from '../app/router';
import { me } from '../app/session';
import { send } from '../app/send';
import { Prompt } from '../ui/dialog';
import { ContextArea, ContextMenu, createContextMenu, type MenuEntry } from '../ui/menu';
import { Popover } from '../ui/popover';
import { changeSaved, type Facet, type SavedView, type Shown, type View, type Views } from './views';

/** Saves what the list shows as the member's own view it is: what it sets is what the list shows now. */
async function update(views: Views) {
    const id = views.here().id;
    if (!id) return;
    try {
        const saved = await send<SavedView>('PATCH', `/me/saved-views/${id}`, { params: views.toSave().params });
        changeSaved((items) => items.map((i) => (i.id === saved.id ? saved : i)));
        navigate(views.keep(views.hrefOf(saved)), { replace: true, scroll: false });
        notify({ kind: 'success', title: t('web.lists.view.updated') });
    } catch (e) {
        failedWrite(e);
    }
}

/** Makes the section's tab show what the list shows now, for everyone. */
async function updateTab(views: Views) {
    const path = views.here().path;
    try {
        await send('PATCH', '/admin/layout/tabs', { path, params: views.now() });
        // The page again, as its tab now shows it.
        navigate(path, { replace: true, scroll: false });
        setTimeout(() => views.refresh(), 0);
        notify({ kind: 'success', title: t('web.lists.tab.updated') });
    } catch (e) {
        failedWrite(e);
    }
}

function Chips(props: { views: Shown; facet: Facet; onPress: (chip: HTMLElement) => void }): JSX.Element {
    const value = () => props.views.now()[props.facet.name] ?? '';
    const chip = (v: () => string, label: () => string) => (
        <button
            type="button"
            class="button chip mini"
            aria-pressed={value() === v() ? 'true' : 'false'}
            data-ui="list-views-choice"
            data-value={v()}
            onClick={(e) => {
                props.onPress(e.currentTarget);
                props.views.show({ [props.facet.name]: v() });
            }}
        >
            {label()}
        </button>
    );
    return (
        <div class="list-views-facet" role="group" aria-label={props.facet.label} data-name={props.facet.name}>
            <span class="list-views-facet-label">{props.facet.label}</span>
            <div class="list-views-chips">
                <Show when={props.facet.any}>{(any) => chip(() => '', any)}</Show>
                <For each={props.views.offered(props.facet)} keyed={(c) => c.value}>
                    {(c) => chip(() => c().value, () => c().label)}
                </For>
            </div>
        </div>
    );
}

/** `title` names the menu, `label` its button, which says how many options differ too. A list with no views to keep has Reset alone at its foot. */
export function ViewMenu(props: { views: Views | Shown; title: string; label: string; face: JSX.Element; size: 'small' | 'mini' }): JSX.Element {
    let close = () => {};
    /** The choice last pressed: the foot comes in over a menu that scrolls, and the choice moves clear of it. */
    let pressed: HTMLElement | undefined;
    createEffect(
        () => props.views.changed().length > 0,
        (foot) => {
            if (foot) pressed?.scrollIntoView({ block: 'nearest' });
        },
    );
    const [saving, setSaving] = createSignal(false);
    const act = (then: () => void) => {
        close();
        then();
    };
    const keeps = () => ('toSave' in props.views ? props.views : null);
    const align = 'align' in props.views ? props.views.align : 'end';
    return (
        <>
            <Popover
                title={props.title}
                label={props.label}
                tip={props.title}
                triggerClass={`button ${props.size} icon list-views-menu`}
                ui="list-display"
                wide
                align={align}
                openOnMount
                trigger={props.face}
                api={(a) => (close = a.close)}
            >
                <div class="list-views-panel">
                    {/* By name, and the choices by value: the list's answer brings them again while the menu is open, and drawn
                        anew they would lose the focus a choice has and the menu its place. */}
                    <For each={props.views.facets()} keyed={(f) => f.name}>
                        {(f) => <Chips views={props.views} facet={f()} onPress={(chip) => (pressed = chip)} />}
                    </For>
                </div>
                <Show when={props.views.changed().length}>
                    <div class="list-views-foot" role="group" aria-label={t('web.lists.changes')} data-ui="list-views-foot">
                        <button type="button" class="button ghost mini" data-ui="list-views-reset" onClick={() => act(() => props.views.reset())}>
                            {t('web.lists.reset')}
                        </button>
                        <Show when={keeps()}>
                            {(views) => (
                                <span class="list-views-end">
                                    <Show when={views().signedIn() && views().here().id}>
                                        <button type="button" class="button ghost mini" data-ui="list-views-update" onClick={() => act(() => void update(views()))}>
                                            {t('web.lists.view.update')}
                                        </button>
                                    </Show>
                                    <Show when={!views().here().id && views().admin() && views().isTab(views().here().path)}>
                                        <button type="button" class="button ghost mini" data-ui="list-tab-update" data-agent-confirm="" onClick={() => act(() => void updateTab(views()))}>
                                            {t('web.lists.tab.update')}
                                        </button>
                                    </Show>
                                    <Show when={views().maySave()}>
                                        <button type="button" class="button ghost mini" data-ui="list-views-save" aria-haspopup="dialog" onClick={() => act(() => setSaving(true))}>
                                            {t('web.lists.view.save')}
                                        </button>
                                    </Show>
                                </span>
                            )}
                        </Show>
                    </div>
                </Show>
            </Popover>
            {/* Beside the popover, not in it: closing the menu would take the dialog with it. */}
            <Show when={keeps()}>{(views) => <SaveDialog views={views()} open={saving()} onClose={() => setSaving(false)} finalFocus={displayButton} />}</Show>
        </>
    );
}

/** Display's button: where focus goes when what had it is gone. */
const displayButton = () => document.querySelector<HTMLElement>('[data-ui="list-display-trigger"]');

/** Words for a write that didn't go. */
const failedWrite = (e: unknown) => notify({ kind: 'error', title: problemText(e) });

/**
 * The "+" after the tabs, once its code is in: the same button, and the save dialog, opened as this mounts (its
 * button pressed).
 */
export function AddView(props: { views: Views; label: string; size: 'small' | 'mini'; icon: JSX.Element }): JSX.Element {
    const [open, setOpen] = createSignal(true);
    let button: HTMLButtonElement | undefined;
    return (
        <>
            <button
                type="button"
                class={`button ${props.size} ghost icon list-views-add`}
                aria-label={props.label}
                title={props.label}
                data-ui="list-views-add"
                aria-haspopup="dialog"
                ref={(el: HTMLButtonElement) => (button = el)}
                onClick={() => setOpen(true)}
            >
                {props.icon}
            </button>
            <SaveDialog views={props.views} open={open()} onClose={() => setOpen(false)} finalFocus={() => button ?? null} />
        </>
    );
}

/**
 * Saves what the list shows as a view: a name, and the view's tab, opened. An admin chooses between a view of their
 * own and a tab of the section for everyone; one who may keep no views of their own makes only the latter.
 */
function SaveDialog(props: { views: Views; open: boolean; onClose: () => void; finalFocus: () => HTMLElement | null }): JSX.Element {
    const [name, setName] = createSignal('');
    const [busy, setBusy] = createSignal(false);
    const [chose, setEveryone] = createSignal(false);
    /** A tab for everyone: chosen, or all that's left when the viewer keeps no views of their own. */
    const everyone = () => chose() || !props.views.mayKeep();
    const [slug, setSlug] = createSignal<string | null>(null);
    // The dialog stays here while it is closed: each opening names a new view, for the member unless they say otherwise.
    createEffect(
        () => props.open,
        (open) => {
            if (!open) return;
            setName('');
            setSlug(null);
            setEveryone(false);
        },
    );
    const root = () => `/${props.views.here().path.split('/').find(Boolean) ?? ''}/`;
    /** The tab's path as its name makes it, until the admin types one. */
    const slugNow = () => slug() ?? slugOf(name());
    const save = async () => {
        const n = name().trim();
        if (!n || busy()) return;
        setBusy(true);
        try {
            const { path, params } = props.views.toSave();
            if (everyone()) {
                const tab = await send<{ path: string }>('POST', '/admin/layout/tabs', { path, name: n, slug: slugNow(), params });
                props.onClose();
                navigate(tab.path, { replace: true, scroll: false });
                notify({ kind: 'success', title: t('web.lists.tab.added') });
                return;
            }
            const saved = await send<SavedView>('POST', '/me/saved-views', { path, name: n, params });
            changeSaved((items) => [...items, saved]);
            props.onClose();
            navigate(props.views.keep(props.views.hrefOf(saved)), { replace: true, scroll: false });
            notify({ kind: 'success', title: t('web.lists.view.saved') });
        } catch (e) {
            failedWrite(e);
        } finally {
            setBusy(false);
        }
    };
    const choice = (value: boolean, label: string) => (
        <button type="button" class="button chip small" aria-pressed={everyone() === value ? 'true' : 'false'} data-ui="list-views-for" data-value={value ? 'everyone' : 'me'} onClick={() => void setEveryone(value)}>
            {label}
        </button>
    );
    return (
        <Prompt open={props.open} title={t('web.lists.view.save_title')} closeLabel={t('web.close')} finalFocus={props.finalFocus()} onDismiss={() => props.onClose()}>
            <NameForm name={name()} setName={setName} busy={busy()} confirm={t('web.save')} onConfirm={save} onCancel={() => props.onClose()} ready={!everyone() || (twoFactor() && /^[a-z0-9-]*[a-z][a-z0-9-]*$/.test(slugNow()))} forEveryone={everyone()}>
                <Show when={props.views.admin()}>
                    <Show when={props.views.mayKeep()}>
                        <div class="list-views-facet" role="group" aria-label={t('web.lists.view.for')}>
                            <span class="list-views-facet-label">{t('web.lists.view.for')}</span>
                            <div class="list-views-chips">
                                {choice(false, t('web.lists.view.for.me'))}
                                {choice(true, t('web.lists.view.for.everyone'))}
                            </div>
                        </div>
                    </Show>
                    <Show when={everyone()}>
                        <TwoFactorNotice />
                        <label class="list-views-facet">
                            <span class="list-views-facet-label">{t('web.lists.view.slug')}</span>
                            <span class="list-views-slug">
                                <span class="list-views-slug-root" aria-hidden="true">{root()}</span>
                                <input class="ui-input" maxlength={40} value={slugNow()} data-ui="list-views-slug" onInput={(e) => setSlug(e.currentTarget.value.toLowerCase())} />
                            </span>
                            <small class="muted">{t('web.lists.view.slug.help')}</small>
                        </label>
                    </Show>
                </Show>
            </NameForm>
        </Prompt>
    );
}

/** Whether the account may change the site's structure now: Studio's writes need two-factor. */
const twoFactor = () => !!me()?.account.two_factor;

/** What a change for everyone needs first, where the account lacks it. */
function TwoFactorNotice(): JSX.Element {
    return (
        <Show when={!twoFactor()}>
            <p class="notice warn" role="note" data-ui="two-factor-notice">
                {t('problem.two_factor_required')}{' '}
                <a href="/settings/security#two-factor" data-ui="two-factor-set-up">
                    {t('web.settings.two_factor.set_up')}
                </a>
            </p>
        </Show>
    );
}

/** A tab's path from its name: lowercase Latin letters, digits and `-`. */
const slugOf = (name: string) =>
    name
        .toLowerCase()
        .normalize('NFKD')
        .replace(/[^a-z0-9]+/g, '-')
        .replace(/^-+|-+$/g, '')
        .slice(0, 40)
        .replace(/-+$/, '');

function NameForm(props: { name: string; setName: (v: string) => void; busy: boolean; confirm: string; onConfirm: () => void; onCancel: () => void; children?: JSX.Element; ready?: boolean; forEveryone?: boolean }): JSX.Element {
    /** Enter in the name's field is the button: what holds one holds the other. */
    const blocked = () => props.busy || !props.name.trim() || props.ready === false;
    return (
        <div class="list-views-dialog" data-ui="list-views-dialog">
            <label class="list-views-facet">
                <span class="list-views-facet-label">{t('web.lists.view.name')}</span>
                <input
                    class="ui-input"
                    maxlength={40}
                    value={props.name}
                    data-ui="list-views-name"
                    onInput={(e) => props.setName(e.currentTarget.value)}
                    onKeyDown={(e) => {
                        if (e.key === 'Enter' && !blocked()) props.onConfirm();
                    }}
                />
            </label>
            {props.children}
            <div class="list-views-actions">
                <button type="button" class="button" data-ui="list-views-dialog-cancel" onClick={() => props.onCancel()}>
                    {t('web.cancel')}
                </button>
                <button type="button" class="button primary" data-ui="list-views-dialog-confirm" data-agent-confirm={props.forEveryone ? '' : undefined} disabled={blocked()} onClick={() => props.onConfirm()}>
                    {props.confirm}
                </button>
            </div>
        </div>
    );
}

const EditIcon = () => (
    <svg class="icon" viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M12 20h9M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4Z" />
    </svg>
);
export const LinkIcon = () => (
    <svg class="icon" viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M10 13a5 5 0 0 0 7.5.5l3-3a5 5 0 0 0-7-7l-1.7 1.7" />
        <path d="M14 11a5 5 0 0 0-7.5-.5l-3 3a5 5 0 0 0 7 7l1.7-1.7" />
    </svg>
);
const CopyIcon = () => (
    <svg class="icon" viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <rect x="9" y="9" width="13" height="13" rx="2" />
        <path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1" />
    </svg>
);
const TrashIcon = () => (
    <svg class="icon" viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M3 6h18M8 6V4h8v2M19 6l-1 14H6L5 6" />
    </svg>
);

/**
 * The member's own views as tabs of the section, each with its menu on a right-click, a long press or Shift+F10:
 * Rename, Copy link, Duplicate and Delete. They are links like the section's tabs; only the menu is this chunk's.
 */
export function PersonalTabs(props: { views: Views }): JSX.Element {
    const menu = createContextMenu<View>();
    const [dialog, setDialog] = createSignal<{ kind: 'rename' | 'duplicate' | 'delete'; view: View; opener: HTMLElement | null } | null>(null);
    const [name, setName] = createSignal('');
    const [busy, setBusy] = createSignal(false);
    const entries = (): MenuEntry[] => [
        { kind: 'action', value: 'rename', label: t('web.lists.view.rename'), icon: EditIcon },
        { kind: 'separator' },
        { kind: 'action', value: 'copy', label: t('web.lists.view.copy_link'), icon: LinkIcon },
        // A copy is a new view, which takes the permission to keep them; those kept already stay the member's to change.
        ...(props.views.mayKeep() ? [{ kind: 'action', value: 'duplicate', label: t('web.lists.view.duplicate'), icon: CopyIcon } as const] : []),
        { kind: 'separator' },
        { kind: 'action', value: 'delete', label: t('web.lists.view.delete'), icon: TrashIcon, destructive: true },
    ];
    const onAction = async (value: string, v: View) => {
        if (value === 'copy') {
            // Its settings alone: `v` names it for its owner only.
            await copyLink(location.origin + v.link, t('web.lists.view.copied'));
            return;
        }
        if (value !== 'rename' && value !== 'duplicate' && value !== 'delete') return;
        setName(value === 'duplicate' ? t('web.lists.view.copy_name', { name: v.name ?? '' }).slice(0, 40) : (v.name ?? ''));
        // Once the menu has closed and given focus back to the tab, which the dialog then returns it to.
        setTimeout(() => setDialog({ kind: value, view: v, opener: document.activeElement as HTMLElement | null }), 0);
    };
    const close = () => setDialog(null);
    /**
     * Focus after a write: the tabs are drawn again from the new list, so the tab the menu opened on may be gone.
     * The renamed tab, the copy, or after a delete Display's button, once the dialog has let go of focus.
     */
    const focusAfter = (id: string | null) =>
        setTimeout(() => {
            const to = id ? document.querySelector<HTMLElement>(`[data-saved-view="${CSS.escape(id)}"]`) : displayButton();
            to?.focus();
        }, 0);
    const confirm = async () => {
        const d = dialog();
        if (!d?.view.id || busy()) return;
        setBusy(true);
        try {
            if (d.kind === 'rename') {
                const saved = await send<SavedView>('PATCH', `/me/saved-views/${d.view.id}`, { name: name().trim() });
                changeSaved((items) => items.map((i) => (i.id === saved.id ? saved : i)));
                close();
                focusAfter(saved.id);
                return;
            } else if (d.kind === 'duplicate') {
                const saved = await send<SavedView>('POST', '/me/saved-views', { path: d.view.path, name: name().trim(), params: d.view.params });
                changeSaved((items) => [...items, saved]);
                close();
                focusAfter(saved.id);
                return;
            } else {
                await send('DELETE', `/me/saved-views/${d.view.id}`);
                changeSaved((items) => items.filter((i) => i.id !== d.view.id));
                // The list stays as it is, at the address the view had: only the tab is gone.
            }
            close();
            focusAfter(null);
        } catch (e) {
            failedWrite(e);
        } finally {
            setBusy(false);
        }
    };
    return (
        <>
            <For each={props.views.personal()} keyed={(v) => v.id}>
                {(v) => (
                    <ContextArea<View, HTMLAnchorElement>
                        menu={menu}
                        payload={v()}
                        render={(p) => (
                            <a {...p} href={props.views.keep(v().href)} class="u-tab" aria-current={props.views.here().id === v().id ? 'page' : undefined} data-ui="page-tab" data-saved-view={v().id} data-menu="">
                                <span>{v().name}</span>
                            </a>
                        )}
                    />
                )}
            </For>
            <ContextMenu menu={menu} entries={entries} onAction={onAction} pendingLabel={t('web.pending')} />
            <Show when={dialog()}>
                {(d) => (
                    <Prompt
                        open
                        title={
                            d().kind === 'rename'
                                ? t('web.lists.view.rename_title')
                                : d().kind === 'duplicate'
                                  ? t('web.lists.view.duplicate_title', { name: d().view.name ?? '' })
                                  : t('web.lists.view.delete_title', { name: d().view.name ?? '' })
                        }
                        description={d().kind === 'delete' ? t('web.lists.view.delete_help') : undefined}
                        closeLabel={t('web.close')}
                        initialFocus={d().kind === 'delete' ? '[data-ui="list-views-dialog-cancel"]' : undefined}
                        finalFocus={d().opener}
                        onDismiss={close}
                    >
                        <Show
                            when={d().kind !== 'delete'}
                            fallback={
                                <div class="list-views-dialog" data-ui="list-views-dialog">
                                    <div class="list-views-actions">
                                        <button type="button" class="button" data-ui="list-views-dialog-cancel" onClick={close}>
                                            {t('web.cancel')}
                                        </button>
                                        <button type="button" class="button danger" data-ui="list-views-dialog-confirm" disabled={busy()} onClick={() => void confirm()}>
                                            {t('web.lists.view.delete_confirm')}
                                        </button>
                                    </div>
                                </div>
                            }
                        >
                            <NameForm
                                name={name()}
                                setName={setName}
                                busy={busy()}
                                confirm={d().kind === 'rename' ? t('web.save') : t('web.lists.view.duplicate_confirm')}
                                onConfirm={() => void confirm()}
                                onCancel={close}
                            />
                        </Show>
                    </Prompt>
                )}
            </Show>
        </>
    );
}

/**
 * One of the section's tabs, for an admin: its menu (right-click, a long press or Shift+F10) renames it or takes it
 * away for everyone. `render` draws the tab as the header does, with what its menu needs.
 */
export function SectionTab(props: { views: Views; path: string; name: string; first: boolean; render: (p: JSX.HTMLAttributes<HTMLAnchorElement>) => JSX.Element }): JSX.Element {
    const menu = createContextMenu<string>();
    const [dialog, setDialog] = createSignal<{ kind: 'rename' | 'remove'; opener: HTMLElement | null } | null>(null);
    const [name, setName] = createSignal('');
    const [busy, setBusy] = createSignal(false);
    // The first tab is where the section opens: it is renamed, never taken away.
    const entries = (): MenuEntry[] => [
        { kind: 'action', value: 'rename', label: t('web.lists.view.rename'), icon: EditIcon },
        ...(props.first ? [] : ([{ kind: 'separator' }, { kind: 'action', value: 'remove', label: t('web.lists.tab.remove'), icon: TrashIcon, destructive: true }] as MenuEntry[])),
    ];
    const onAction = (value: string) => {
        if (value !== 'rename' && value !== 'remove') return;
        setName(props.name);
        setTimeout(() => setDialog({ kind: value, opener: document.activeElement as HTMLElement | null }), 0);
    };
    const close = () => setDialog(null);
    const confirm = async () => {
        const d = dialog();
        if (!d || busy()) return;
        setBusy(true);
        try {
            const path = props.path;
            if (d.kind === 'rename') await send('PATCH', '/admin/layout/tabs', { path, name: name().trim() });
            else await send('DELETE', `/admin/layout/tabs?path=${encodeURIComponent(path)}`);
            close();
            notify({ kind: 'success', title: t(d.kind === 'rename' ? 'web.lists.tab.updated' : 'web.lists.tab.removed') });
            // The page again, with its tabs as they are now; focus on the renamed tab, or on Display.
            props.views.refresh(() => {
                const to = d.kind === 'rename' ? document.querySelector<HTMLElement>(`[data-ui="page-tab"][href="${CSS.escape(props.views.keep(path))}"]`) : null;
                (to ?? displayButton())?.focus();
            });
        } catch (e) {
            failedWrite(e);
        } finally {
            setBusy(false);
        }
    };
    return (
        <>
            <ContextArea<string, HTMLAnchorElement> menu={menu} payload={props.path} render={(p) => props.render(merge(p, { 'data-menu': '' }) as JSX.HTMLAttributes<HTMLAnchorElement>)} />
            <ContextMenu menu={menu} entries={entries} onAction={onAction} pendingLabel={t('web.pending')} />
            <Show when={dialog()}>
                {(d) => (
                    <Prompt
                        open
                        title={d().kind === 'rename' ? t('web.lists.tab.rename_title') : t('web.lists.tab.remove_title', { name: props.name })}
                        description={d().kind === 'remove' ? t('web.lists.tab.remove_help') : undefined}
                        closeLabel={t('web.close')}
                        initialFocus={d().kind === 'remove' ? '[data-ui="list-views-dialog-cancel"]' : undefined}
                        finalFocus={d().opener}
                        onDismiss={close}
                    >
                        <Show
                            when={d().kind === 'rename'}
                            fallback={
                                <div class="list-views-dialog" data-ui="list-views-dialog">
                                    <TwoFactorNotice />
                                    <div class="list-views-actions">
                                        <button type="button" class="button" data-ui="list-views-dialog-cancel" onClick={close}>
                                            {t('web.cancel')}
                                        </button>
                                        <button type="button" class="button danger" data-ui="list-views-dialog-confirm" data-agent-confirm="" disabled={busy() || !twoFactor()} onClick={() => void confirm()}>
                                            {t('web.lists.tab.remove_confirm')}
                                        </button>
                                    </div>
                                </div>
                            }
                        >
                            <NameForm name={name()} setName={setName} busy={busy()} confirm={t('web.save')} onConfirm={() => void confirm()} onCancel={close} ready={twoFactor()} forEveryone>
                                <TwoFactorNotice />
                            </NameForm>
                        </Show>
                    </Prompt>
                )}
            </Show>
        </>
    );
}
