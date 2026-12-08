/**
 * Shared Archetype 5 Manage / Grid primitives for Studio:
 * - ManageThumb: 36x36px 8px-rounded category badge or 32x32px circular avatar.
 * - ManageActions: max 2 inline ghost icon buttons (36px std / 32px compact + 44px touch target)
 *   plus overflow ellipsis menu (`Menu`).
 * - ManageBulkBar: contextual bulk selection toolbar shown above manage tables/lists.
 */
import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { Menu, type MenuEntry } from '../ui/menu';

const initial = (name: string): string => ([...name.trim()][0] ?? '?').toUpperCase();

export type ManageIconName = 'edit' | 'delete' | 'retry' | 'manage' | 'view' | 'check' | 'x' | 'dots';

const PATHS: Record<ManageIconName, () => JSX.Element> = {
    edit: () => (
        <path d="M12 3H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7M18.375 2.625a1 1 0 0 1 3 3l-9.013 9.014a2 2 0 0 1-.853.505l-2.873.84a.5.5 0 0 1-.62-.62l.84-2.873a2 2 0 0 1 .506-.852z" />
    ),
    delete: () => (
        <>
            <path d="M10 11v6" />
            <path d="M14 11v6" />
            <path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6" />
            <path d="M3 6h18" />
            <path d="M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2" />
        </>
    ),
    retry: () => (
        <>
            <path d="M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8" />
            <path d="M21 3v5h-5" />
        </>
    ),
    manage: () => (
        <>
            <line x1="21" x2="14" y1="4" y2="4" />
            <line x1="10" x2="3" y1="4" y2="4" />
            <line x1="21" x2="12" y1="12" y2="12" />
            <line x1="8" x2="3" y1="12" y2="12" />
            <line x1="21" x2="16" y1="20" y2="20" />
            <line x1="12" x2="3" y1="20" y2="20" />
            <line x1="14" x2="14" y1="2" y2="6" />
            <line x1="8" x2="8" y1="10" y2="14" />
            <line x1="16" x2="16" y1="18" y2="22" />
        </>
    ),
    view: () => (
        <>
            <path d="M2.062 12.348a1 1 0 0 1 0-.696 10.75 10.75 0 0 1 19.876 0 1 1 0 0 1 0 .696 10.75 10.75 0 0 1-19.876 0" />
            <circle cx="12" cy="12" r="3" />
        </>
    ),
    check: () => <path d="M20 6 9 17l-5-5" />,
    x: () => (
        <>
            <path d="M18 6 6 18" />
            <path d="m6 6 12 12" />
        </>
    ),
    dots: () => (
        <>
            <circle cx="5" cy="12" r="1.6" fill="currentColor" stroke="none" />
            <circle cx="12" cy="12" r="1.6" fill="currentColor" stroke="none" />
            <circle cx="19" cy="12" r="1.6" fill="currentColor" stroke="none" />
        </>
    ),
};

export function ManageIcon(props: { name: ManageIconName }): JSX.Element {
    return (
        <svg
            viewBox="0 0 24 24"
            width="16"
            height="16"
            fill="none"
            stroke="currentColor"
            stroke-width="2"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
        >
            {PATHS[props.name]()}
        </svg>
    );
}

export function ManageThumb(props: {
    name: string;
    kind?: 'badge' | 'avatar';
    category?: string;
    src?: string | null;
}): JSX.Element {
    const cls = () =>
        props.kind === 'avatar'
            ? 'manage-thumb avatar'
            : `manage-thumb app-badge`;
    return (
        <span class={cls()} data-cat={props.category} aria-hidden="true">
            <Show when={props.src} fallback={initial(props.name)}>
                {(src) => <img src={`${src()}?size=thumb`} alt="" loading="lazy" />}
            </Show>
        </span>
    );
}

export type ManageAction = {
    id: string;
    label: string;
    icon: ManageIconName;
    danger?: boolean;
    disabled?: boolean;
    ui?: string;
    expanded?: boolean;
    popup?: 'dialog' | 'menu';
    onClick: (el: HTMLElement) => void;
};

export function ManageActions(props: { actions: ManageAction[]; subject: string }): JSX.Element {
    const inline = () => props.actions.slice(0, 2);
    const overflow = () => props.actions.slice(2);
    const entries = (): MenuEntry[] =>
        overflow().map((a) => ({
            kind: 'action' as const,
            value: a.id,
            label: a.label,
            destructive: a.danger,
            icon: () => <ManageIcon name={a.icon} />,
        }));

    return (
        <span class="manage-actions">
            <For each={inline()}>
                {(a) => (
                    <button
                        type="button"
                        class={`button ghost icon small${a.danger ? ' manage-danger-btn' : ''}`}
                        data-ui={a.ui}
                        title={a.label}
                        aria-label={a.label}
                        aria-disabled={a.disabled ? 'true' : undefined}
                        aria-expanded={a.expanded === undefined ? undefined : a.expanded ? 'true' : 'false'}
                        aria-haspopup={a.popup}
                        onClick={(e) => !a.disabled && a.onClick(e.currentTarget)}
                    >
                        <ManageIcon name={a.icon} />
                    </button>
                )}
            </For>
            <Show when={overflow().length > 0}>
                <Menu
                    trigger={<ManageIcon name="dots" />}
                    label={t('web.manage.more_actions', { name: props.subject })}
                    triggerClass="button ghost icon small"
                    entries={entries()}
                    onAction={(value) => {
                        const target = overflow().find((a) => a.id === value);
                        if (target && !target.disabled) target.onClick(document.activeElement as HTMLElement);
                    }}
                    pendingLabel={t('web.pending')}
                />
            </Show>
        </span>
    );
}

export function ManageBulkBar(props: {
    count: number;
    onClear: () => void;
    children: JSX.Element;
}): JSX.Element {
    return (
        <Show when={props.count > 0}>
            <div class="manage-bulk-bar" role="region" aria-live="polite" data-ui="manage-bulk-bar">
                <span class="u-pill accent" data-ui="manage-bulk-count">
                    {t('web.manage.selected', { count: props.count })}
                </span>
                <div class="manage-bulk-actions">
                    {props.children}
                    <button type="button" class="button ghost small" data-ui="manage-bulk-clear" onClick={props.onClear}>
                        {t('web.manage.clear')}
                    </button>
                </div>
            </div>
        </Show>
    );
}
