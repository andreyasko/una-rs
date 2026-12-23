/**
 * Adding a tab to a profile's or a group's page and changing one (added-tabs.tsx): what it is called, which of the
 * profile's lists it shows, from which category and in which order; its place among the others; and taking it away.
 * Loaded when "+" is first pressed, or for one who may change tabs once their page is idle.
 */
import { createSignal, createUniqueId, merge, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { navigate } from '../app/router';
import { Icon } from '../frame/icon';
import { LinkIcon } from '../lists/view-menus';
import { facetsOf } from '../lists/views';
import { Prompt } from '../ui/dialog';
import { ChoiceControl } from '../ui/form-controls';
import { ContextArea, ContextMenu, createContextMenu, type MenuEntry } from '../ui/menu';
import { CONTENT_KINDS, type ContentKind } from './address';
import * as api from './api';
import type { PageTabs, ProfileTab } from './added-tabs';

const failedWrite = (e: unknown) => notify({ kind: 'error', title: problemText(e) });
const tabLink = (id: string) => document.querySelector<HTMLElement>(`.page-head-tabs [data-section="${CSS.escape(id)}"]`);
/** The page read again after a write. One that can't be read now still has the write: only what shows is older. */
const drawnAgain = (tabs: PageTabs): Promise<boolean> => tabs.changed().then(
    () => true,
    () => false,
);
/** After a write the tabs are drawn again: focus goes to the tab it was about, once the dialog has let go of it. */
const focusTab = (id: string) => setTimeout(() => tabLink(id)?.focus(), 0);

/** "+", once its code is in: the same button, with the dialog open, since its button was pressed. */
export function AddTab(props: { tabs: PageTabs; label: string; size: 'mini' | 'small'; icon: JSX.Element }): JSX.Element {
    const [open, setOpen] = createSignal(true);
    let button: HTMLButtonElement | undefined;
    return (
        <>
            <button type="button" class={`button ${props.size} ghost icon list-views-add`} aria-label={props.label} title={props.label} data-ui="profile-tab-add" aria-haspopup="dialog" ref={(el: HTMLButtonElement) => (button = el)} onClick={() => setOpen(true)}>
                {props.icon}
            </button>
            <Show when={open()}>
                <TabDialog tabs={props.tabs} opener={() => button ?? null} onClosed={() => setOpen(false)} />
            </Show>
        </>
    );
}

/** A tab's name, its list and what the list is asked for; `tab`, the one being changed. */
function TabDialog(props: { tabs: PageTabs; tab?: ProfileTab; opener: () => HTMLElement | null; onClosed: () => void }): JSX.Element {
    const was = props.tab;
    const [name, setName] = createSignal(was?.name ?? '');
    const [kind, setKind] = createSignal<ContentKind>((was?.kind.split('.')[0] as ContentKind | undefined) ?? 'posts');
    const [params, setParams] = createSignal<Record<string, string>>({ ...was?.params });
    const [busy, setBusy] = createSignal(false);
    const field = createUniqueId();
    const ids = { kind: createUniqueId(), category: createUniqueId(), sort: createUniqueId(), when: createUniqueId() };
    const kinds = CONTENT_KINDS.map((k) => ({ value: k, label: t(`web.profile.kind.${k}`) }));
    const kindName = () => t(`web.profile.kind.${kind()}`);
    const facet = (which: string) => facetsOf(`${kind()}.list`).find((f) => f.name === which);
    const choices = (which: string) => facet(which)?.choices() ?? [];
    const set = (which: string, value: string) => setParams({ ...params(), [which]: value });
    // Another kind of list has its own categories and orders.
    const pick = (value: string) => {
        setKind(value as ContentKind);
        setParams({});
    };
    const save = async () => {
        if (busy()) return;
        setBusy(true);
        const body = { name: name().trim() || kindName(), kind: `${kind()}.list`, params: Object.fromEntries(Object.entries(params()).filter(([, v]) => v)) };
        try {
            const saved = await (was ? api.changeTab(props.tabs.id, was.id, body) : api.addTab(props.tabs.id, body));
            const drawn = await drawnAgain(props.tabs);
            props.onClosed();
            if (was) notify({ kind: 'success', title: t('web.lists.tab.updated') });
            else if (drawn) navigate(saved.path);
            focusTab(saved.id);
        } catch (e) {
            failedWrite(e);
        } finally {
            setBusy(false);
        }
    };
    return (
        <Prompt open title={t(was ? 'web.profile.tab.edit_title' : 'web.profile.tab.add')} description={t('web.profile.tab.audience')} closeLabel={t('web.close')} finalFocus={props.opener()} onDismiss={props.onClosed}>
            <form
                class="list-views-dialog"
                data-ui="profile-tab-dialog"
                onSubmit={(e) => {
                    e.preventDefault();
                    void save();
                }}
            >
                <div class="ui-field">
                    <label class="ui-label" for={field}>
                        {t('web.lists.view.name')}
                    </label>
                    <input id={field} class="ui-input" maxlength={40} value={name()} placeholder={kindName()} data-ui="profile-tab-name" onInput={(e) => setName(e.currentTarget.value)} />
                </div>
                <ChoiceControl label={t('web.profile.tab.shows')} choices={kinds} value={kind()} required onChange={pick} id={ids.kind} ui="profile-tab-kind" />
                <Show when={choices('category').length}>
                    <ChoiceControl label={t('web.lists.filter.category')} choices={choices('category')} none={t('web.lists.filter.category.any')} value={params().category ?? ''} onChange={(v) => set('category', v)} id={ids.category} ui="profile-tab-category" />
                </Show>
                <Show when={choices('sort').length}>
                    <ChoiceControl label={t('web.lists.order')} choices={choices('sort')} value={params().sort ?? choices('sort')[0]!.value} required onChange={(v) => set('sort', v)} id={ids.sort} ui="profile-tab-sort" />
                </Show>
                <Show when={kind() === 'events'}>
                    <ChoiceControl
                        label={t('web.profile.tab.when')}
                        choices={['upcoming', 'past'].map((value) => ({ value, label: t(`web.profile.tab.when.${value}`) }))}
                        value={params().when ?? 'upcoming'}
                        required
                        onChange={(v) => set('when', v)}
                        id={ids.when} ui="profile-tab-when"
                    />
                </Show>
                <div class="list-views-actions">
                    <button type="button" class="button" data-ui="profile-tab-cancel" onClick={() => props.onClosed()}>
                        {t('web.cancel')}
                    </button>
                    <button type="submit" class="button primary" data-ui="profile-tab-save" data-agent-confirm="" aria-disabled={busy() ? 'true' : undefined}>
                        {t(was ? 'web.save' : 'web.profile.tab.add_confirm')}
                    </button>
                </div>
            </form>
        </Prompt>
    );
}

/** Which way along the tabs' line: they run from the right in a right-to-left language. */
const Arrow = (props: { to: 'start' | 'end' }) => (
    <svg class="icon" viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d={(props.to === 'start') === (document.documentElement.dir === 'rtl') ? 'M5 12h14m-7-7 7 7-7 7' : 'M19 12H5m7 7-7-7 7-7'} />
    </svg>
);

/** An added tab's own menu, for one who may change it. */
export function TabMenu(props: { tabs: PageTabs; id: string; render: (more: JSX.HTMLAttributes<HTMLAnchorElement>) => JSX.Element }): JSX.Element {
    const menu = createContextMenu<string>();
    const [dialog, setDialog] = createSignal<{ kind: 'edit' | 'remove'; tab: ProfileTab; opener: HTMLElement | null } | null>(null);
    const [busy, setBusy] = createSignal(false);
    const at = () => props.tabs.items().findIndex((i) => i.id === props.id);
    const entries = (): MenuEntry[] => {
        const move: MenuEntry[] = [];
        if (at() > 0) move.push({ kind: 'action', value: 'earlier', label: t('web.profile.tab.earlier'), icon: () => <Arrow to="start" /> });
        if (at() < props.tabs.items().length - 1) move.push({ kind: 'action', value: 'later', label: t('web.profile.tab.later'), icon: () => <Arrow to="end" /> });
        return [
            { kind: 'action', value: 'edit', label: t('web.profile.tab.edit'), icon: () => <Icon name="pencil" /> },
            ...move,
            { kind: 'separator' },
            { kind: 'action', value: 'copy', label: t('web.lists.view.copy_link'), icon: LinkIcon },
            { kind: 'separator' },
            { kind: 'action', value: 'remove', label: t('web.profile.tab.remove'), icon: () => <Icon name="trash" />, destructive: true },
        ];
    };
    const close = () => setDialog(null);
    const onAction = async (value: string) => {
        const tab = props.tabs.items()[at()];
        if (!tab) return;
        if (value === 'copy') {
            try {
                await navigator.clipboard.writeText(location.origin + tab.path);
                notify({ kind: 'success', title: t('web.lists.view.copied') });
            } catch {
                notify({ kind: 'error', title: t('web.profile.link_failed', { url: location.origin + tab.path }) });
            }
        } else if (value === 'earlier' || value === 'later') {
            const ids = props.tabs.items().map((i) => i.id);
            const from = at();
            ids.splice(from + (value === 'earlier' ? -1 : 1), 0, ...ids.splice(from, 1));
            try {
                await api.orderTabs(props.tabs.id, ids);
                await drawnAgain(props.tabs);
                focusTab(tab.id);
            } catch (e) {
                failedWrite(e);
            }
        } else if (value === 'edit' || value === 'remove') {
            // Once the menu has closed and given focus back to the tab, which the dialog then returns it to.
            setTimeout(() => setDialog({ kind: value, tab, opener: document.activeElement as HTMLElement | null }), 0);
        }
    };
    const remove = async (tab: ProfileTab) => {
        if (busy()) return;
        setBusy(true);
        try {
            await api.removeTab(props.tabs.id, tab.id);
            // Off it first, so the page isn't left on a tab it no longer has.
            if (location.pathname === tab.path) navigate(props.tabs.page, { replace: true });
            close();
            notify({ kind: 'success', title: t('web.lists.tab.removed') });
            await drawnAgain(props.tabs);
            setTimeout(() => document.querySelector<HTMLElement>('.page-head-tabs .u-tab')?.focus(), 0);
        } catch (e) {
            failedWrite(e);
        } finally {
            setBusy(false);
        }
    };
    return (
        <>
            <ContextArea<string, HTMLAnchorElement> menu={menu} payload={props.id} render={(p) => props.render(merge(p, { 'data-menu': '' }) as JSX.HTMLAttributes<HTMLAnchorElement>)} />
            <ContextMenu menu={menu} entries={entries} onAction={onAction} pendingLabel={t('web.pending')} />
            <Show when={dialog()?.kind === 'edit' ? dialog() : null}>{(d) => <TabDialog tabs={props.tabs} tab={d().tab} opener={() => d().opener} onClosed={close} />}</Show>
            <Show when={dialog()?.kind === 'remove' ? dialog() : null}>
                {(d) => (
                    <Prompt
                        open
                        title={t('web.profile.tab.remove_title', { name: d().tab.name })}
                        description={t('web.profile.tab.remove_help')}
                        closeLabel={t('web.close')}
                        initialFocus='[data-ui="profile-tab-cancel"]'
                        finalFocus={d().opener}
                        onDismiss={close}
                    >
                        <div class="list-views-actions" data-ui="profile-tab-dialog">
                            <button type="button" class="button" data-ui="profile-tab-cancel" onClick={close}>
                                {t('web.cancel')}
                            </button>
                            <button type="button" class="button danger" data-ui="profile-tab-remove" data-agent-confirm="" aria-disabled={busy() ? 'true' : undefined} onClick={() => void remove(d().tab)}>
                                {t('web.lists.tab.remove_confirm')}
                            </button>
                        </div>
                    </Prompt>
                )}
            </Show>
        </>
    );
}
