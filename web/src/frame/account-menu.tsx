/**
 * The account menu (Account Dropdown Option A): loaded when its button is
 * hovered, focused or pressed (`frame.tsx`'s OnIntent).
 *
 * Sizes are the shared ladder's, never this file's: icons are `Icon` drawn at the size of the slot that holds them
 * (a row's `--icon-sm`, 20 px / 18 compact; a chevron's `--icon-xs`; a button's own), avatars `--avatar-sm`, rows
 * `--row-menu-height`, the width `--menu-width` (docs/web-controls.md, "Sizes come from tokens"). `/ui/overlays`
 * draws this same component, standard and compact, and measures it against those tokens.
 *
 * Structure:
 * - Current profile row link (`--avatar-sm`, no online dot)
 * - Inset 1px separator
 * - Up to 3 clickable other profile switch rows (`refresh-ccw-dot` + "Switch to [name]" tooltip)
 * - Full-width secondary "Manage profiles" CTA (`/settings/profiles`, excluded from glider)
 * - Inset 1px separator
 * - Account menu items from `GET /layout/navigation` with icons, active highlight & unread badges
 * - Destructive "Sign out"
 * - Inset 1px separator + compact mini-footer (the site footer menu's pages, frame/footer.tsx, + theme & preferences tools)
 */
import { For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Me } from '../app/api';
import { signOut, switchProfile } from '../app/auth';
import { profilePath } from '../app/embedded';
import { t } from '../app/i18n';
import { navigation, type NavLink } from '../app/navigation';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { useLocation, useNavigate } from '../app/router';
import { canOpenStudio } from '../app/studio-access';
import { setTheme, theme, withoutTransitions } from '../app/theme';
import { Menu, type MenuEntry } from '../ui/menu';
import { Icon } from './icon';
import type { Opened } from './intent';
import { countOf, hrefOf, isCurrent, labelOf, sameAs, shownHere } from './links';

const page = (id: string, path: string, key: string): NavLink => ({ id, label: '', label_key: key, icon: null, target: { type: 'route', path }, emphasis: 'default', count: null }) as NavLink;
const FOOT_FALLBACK: NavLink[] = [page('about', '/about', 'menu.about'), page('terms', '/terms', 'menu.terms'), page('privacy', '/privacy', 'menu.privacy')];

const STUDIO = { target: { type: 'action', action: 'studio' } } as NavLink;
const isSignOut = (l: NavLink) => l.target.type === 'action' && (l.target as { action: string }).action === 'sign_out';

function SmallAvatar(props: { name: string; avatar: string | null }): JSX.Element {
    const initial = () => props.name.slice(0, 1).toUpperCase() || '?';
    return (
        <span class="ui-avatar-sm" aria-hidden="true">
            <Show when={props.avatar} fallback={initial()}>
                {(src) => <img src={`${src()}?size=thumb`} alt="" loading="lazy" />}
            </Show>
        </span>
    );
}

export function AccountMenu(props: { me: Me; items: NavLink[]; trigger: JSX.Element; label: string; opened?: Opened; triggerClass?: string; side?: 'bottom' | 'top'; align?: 'start' | 'end'; onAction?: (value: string) => void }): JSX.Element {
    const location = useLocation();
    const navigate = useNavigate();
    const active = () => props.me.profiles.find((p) => p.id === props.me.active_profile_id) ?? props.me.profiles[0] ?? null;

    const isDark = () => theme() === 'dark' || (theme() === 'system' && typeof matchMedia === 'function' && matchMedia('(prefers-color-scheme: dark)').matches);
    const toggleTheme = () => withoutTransitions(() => setTheme(isDark() ? 'light' : 'dark'));

    const entries = (): MenuEntry[] => {
        const list: MenuEntry[] = [];
        const others = props.me.profiles.filter((p) => p.id !== props.me.active_profile_id).slice(0, 3);
        for (const p of others) {
            list.push({
                kind: 'action',
                value: `switch:${p.id}`,
                label: p.display_name,
                subtitle: p.handle ? `@${p.handle}` : undefined,
                tooltip: t('web.account.switch_to', { name: p.display_name }),
                avatar: () => <SmallAvatar name={p.display_name} avatar={p.avatar} />,
                trailing: () => (
                    <span class="ui-menu-switch-icon" aria-hidden="true">
                        <Icon name="refresh-ccw-dot" />
                    </span>
                ),
            });
        }
        list.push({
            kind: 'raw',
            id: 'manage-profiles',
            render: (close) => (
                <div class="ui-menu-manage" data-no-glider>
                    <a class="button secondary small" href="/settings/profiles" data-ui="manage-profiles" onClick={close}>
                        <Icon name="circle-user-round" />
                        <span>{t('web.account.manage_profiles')}</span>
                    </a>
                </div>
            ),
        });
        list.push({ kind: 'separator' });

        const items = props.items.filter(shownHere);
        const links = items.filter((l) => !isSignOut(l) && hrefOf(l) !== null);
        for (const l of links) {
            const href = hrefOf(l)!;
            const count = countOf(l);
            list.push({
                kind: 'link',
                href,
                label: labelOf(l),
                icon: l.icon ? () => <Icon name={l.icon} /> : undefined,
                current: isCurrent(location.pathname, href),
                badge: count > 0 ? count : undefined,
                badgeLabel: count > 0 ? t('web.nav.count', { count }) : undefined,
            });
        }
        if (canOpenStudio(props.me) && !links.some((l) => sameAs(l, STUDIO))) {
            list.push({
                kind: 'link',
                href: '/studio',
                label: t('menu.studio'),
                icon: () => <Icon name="wrench" />,
                current: isCurrent(location.pathname, '/studio'),
            });
        }
        list.push({ kind: 'separator' });
        const out = items.find(isSignOut);
        list.push({
            kind: 'action',
            value: 'sign-out',
            label: out ? labelOf(out) : t('menu.sign_out'),
            icon: () => <Icon name="log-out" />,
            destructive: true,
        });
        return list;
    };

    const header = (close: () => void): JSX.Element | null => {
        const p = active();
        if (!p) return null;
        const href = profilePath(p);
        return (
            <>
                <a
                    href={href}
                    class="ui-menu-profile"
                    data-ui="account-profile"
                    data-no-glider
                    aria-current={isCurrent(location.pathname, href) ? 'page' : undefined}
                    onClick={close}
                >
                    <SmallAvatar name={p.display_name} avatar={p.avatar} />
                    <span class="ui-menu-profile-name">
                        <strong>{p.display_name}</strong>
                        <Show when={p.handle}>{(h) => <small>@{h()}</small>}</Show>
                    </span>
                    <span class="ui-menu-switch-icon" aria-hidden="true">
                        <Icon name="chevron-right" />
                    </span>
                </a>
                <div class="ui-separator" role="separator" />
            </>
        );
    };

    // The site footer's pages (its menu, frame/footer.tsx), as UNA's account popup repeats `sys_footer`; this site's
    // three before the navigation says (a server from before the footer).
    const footLinks = (): NavLink[] => {
        const items = navigation()?.footer?.items;
        if (!items) return FOOT_FALLBACK;
        return items.filter((l) => l.target.type === 'route' && shownHere(l) && hrefOf(l) !== null);
    };
    const footer = (close: () => void): JSX.Element => (
        <>
            <div class="ui-separator" role="separator" />
            <div class="ui-menu-foot" data-no-glider role="group" aria-label={t('web.account.footer_label')}>
                <div class="ui-menu-foot-links">
                    <For each={footLinks()}>
                        {(link) => (
                            <a href={hrefOf(link)!} onClick={close}>
                                {labelOf(link)}
                            </a>
                        )}
                    </For>
                </div>
                <div class="ui-menu-foot-tools">
                    <button
                        type="button"
                        class="button ghost icon mini"
                        data-ui="account-theme-toggle"
                        aria-label={t(isDark() ? 'web.display.theme.light' : 'web.display.theme.dark')}
                        title={t(isDark() ? 'web.display.theme.light' : 'web.display.theme.dark')}
                        onClick={toggleTheme}
                    >
                        <Icon name="sun-moon" />
                    </button>
                    <a
                        href="/settings/account"
                        class="button ghost icon mini"
                        data-ui="account-preferences"
                        aria-label={t('web.settings.section.account')}
                        title={t('web.settings.section.account')}
                        onClick={close}
                    >
                        <Icon name="sliders-horizontal" />
                    </a>
                </div>
            </div>
        </>
    );

    return (
        <Menu
            trigger={props.trigger}
            label={props.label}
            triggerClass={props.triggerClass ?? 'button ghost account-button'}
            side={props.side}
            align={props.align}
            popupClass="ui-menu-account"
            header={header}
            footer={footer}
            native={false}
            entries={entries()}
            openOnMount={props.opened}
            pendingLabel={t('web.pending')}
            onAction={async (value) => {
                // The showcase draws this same menu and says what was chosen instead of doing it.
                if (props.onAction) return props.onAction(value);
                if (value.startsWith('switch:')) {
                    const id = value.slice('switch:'.length);
                    try {
                        await switchProfile(id);
                        notify({ title: t('web.account.switched'), kind: 'success' });
                    } catch (e) {
                        notify({ title: problemText(e), kind: 'error' });
                    }
                    return;
                }
                if (value !== 'sign-out') return;
                try {
                    await signOut();
                    navigate('/');
                    notify({ title: t('web.account.signed_out') });
                } catch (e) {
                    notify({ title: problemText(e), kind: 'error' });
                }
            }}
        />
    );
}
