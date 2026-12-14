/**
 * The account menu (Account Dropdown Option A): loaded when its button is
 * hovered, focused or pressed (`frame.tsx`'s OnIntent).
 *
 * Structure:
 * - Current profile row link (32x32 / 28x28 avatar, no online dot)
 * - Inset 1px separator
 * - Up to 3 clickable other profile switch rows (`refresh-ccw-dot` + "Switch to [name]" tooltip)
 * - Full-width secondary "Manage profiles" CTA (`/settings/profiles`, excluded from glider)
 * - Inset 1px separator
 * - Account menu items from `GET /layout/navigation` with icons, active highlight & unread badges
 * - Destructive "Sign out"
 * - Inset 1px separator + compact mini-footer (About/Terms/Privacy + theme & preferences tools)
 */
import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Me } from '../app/api';
import { signOut, switchProfile } from '../app/auth';
import { profilePath } from '../app/embedded';
import { t } from '../app/i18n';
import type { NavLink } from '../app/navigation';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { useLocation, useNavigate } from '../app/router';
import { canOpenStudio } from '../app/studio-access';
import { setTheme, theme, withoutTransitions } from '../app/theme';
import { Menu, type MenuEntry } from '../ui/menu';
import { ALIASES, ICONS } from './icons.gen';
import type { Opened } from './intent';
import { countOf, hrefOf, isCurrent, labelOf, sameAs, shownHere } from './links';

const STUDIO = { target: { type: 'action', action: 'studio' } } as NavLink;
const isSignOut = (l: NavLink) => l.target.type === 'action' && (l.target as { action: string }).action === 'sign_out';

function Lucide(props: { name: string; size?: number }): JSX.Element {
    const resolved = () => ALIASES[props.name] ?? props.name;
    const inner = () => ICONS[resolved()] ?? '<circle cx="12" cy="12" r="3"/>';
    const sz = () => props.size ?? 18;
    return (
        <svg
            viewBox="0 0 24 24"
            width={sz()}
            height={sz()}
            fill="none"
            stroke="currentColor"
            stroke-width="1.8"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
            innerHTML={inner()}
        />
    );
}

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

export function AccountMenu(props: { me: Me; items: NavLink[]; trigger: JSX.Element; label: string; opened: Opened; triggerClass?: string; side?: 'bottom' | 'top'; align?: 'start' | 'end' }): JSX.Element {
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
                        <Lucide name="refresh-ccw-dot" size={16} />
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
                        <Lucide name="circle-user-round" size={16} />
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
                icon: l.icon ? () => <Lucide name={l.icon!} size={18} /> : undefined,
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
                icon: () => <Lucide name="wrench" size={18} />,
                current: isCurrent(location.pathname, '/studio'),
            });
        }
        list.push({ kind: 'separator' });
        const out = items.find(isSignOut);
        list.push({
            kind: 'action',
            value: 'sign-out',
            label: out ? labelOf(out) : t('menu.sign_out'),
            icon: () => <Lucide name="log-out" size={18} />,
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
                        <Lucide name="chevron-right" size={16} />
                    </span>
                </a>
                <div class="ui-separator" role="separator" />
            </>
        );
    };

    const footer = (close: () => void): JSX.Element => (
        <>
            <div class="ui-separator" role="separator" />
            <div class="ui-menu-foot" data-no-glider role="group" aria-label={t('web.account.footer_label')}>
                <div class="ui-menu-foot-links">
                    <a href="/about" onClick={close}>
                        {t('menu.about')}
                    </a>
                    <a href="/terms" onClick={close}>
                        {t('menu.terms')}
                    </a>
                    <a href="/privacy" onClick={close}>
                        {t('menu.privacy')}
                    </a>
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
                        <Lucide name="sun-moon" size={15} />
                    </button>
                    <a
                        href="/settings/account"
                        class="button ghost icon mini"
                        data-ui="account-preferences"
                        aria-label={t('web.settings.section.account')}
                        title={t('web.settings.section.account')}
                        onClick={close}
                    >
                        <Lucide name="sliders-horizontal" size={15} />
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
