/**
 * The account menu in the top bar: the profiles this session can act as (a
 * radio group, when the account has more than one), then the site's account
 * menu (the `navigation` settings' `account_menu`, UNA's member toolbar)
 * with each item's count, and Studio for those who may open it when that
 * menu doesn't have it. Sign-out is the menu's `sign_out` action, last if
 * the menu has none. Loaded on intent (`OnIntent`), with UI SDK's menu.
 */
import { useNavigate } from '../app/router';
import type { JSX } from '@solidjs/web';
import { Menu, type MenuEntry } from '../ui/menu';
import type { Me } from '../app/api';
import { signOut, switchProfile } from '../app/auth';
import { t } from '../app/i18n';
import type { NavLink } from '../app/navigation';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { canOpenStudio } from '../app/studio-access';
import { countOf, hrefOf, labelOf, sameAs, shownHere } from './links';
import type { Opened } from './intent';

const STUDIO = { target: { type: 'action', action: 'studio' } } as NavLink;
const isSignOut = (l: NavLink) => l.target.type === 'action' && (l.target as { action: string }).action === 'sign_out';

export function AccountMenu(props: { me: Me; items: NavLink[]; trigger: JSX.Element; label: string; opened: Opened }): JSX.Element {
    const navigate = useNavigate();
    const entries = (): MenuEntry[] => {
        const list: MenuEntry[] = [];
        if (props.me.profiles.length > 1) {
            list.push({
                kind: 'choice',
                name: 'profile',
                label: t('web.account.act_as'),
                value: props.me.active_profile_id ?? '',
                options: props.me.profiles.map((p) => ({ value: p.id, label: p.display_name, hint: p.handle ? '@' + p.handle : undefined })),
            });
            list.push({ kind: 'separator' });
        }
        const items = props.items.filter(shownHere);
        const links = items.filter((l) => !isSignOut(l) && hrefOf(l) !== null);
        for (const l of links) {
            const count = countOf(l);
            list.push({ kind: 'link', href: hrefOf(l)!, label: labelOf(l), badge: count > 0 ? count : undefined, badgeLabel: count > 0 ? t('web.nav.count', { count }) : undefined });
        }
        if (canOpenStudio(props.me) && !links.some((l) => sameAs(l, STUDIO))) list.push({ kind: 'link', href: '/studio', label: t('menu.studio') });
        list.push({ kind: 'separator' });
        const out = items.find(isSignOut);
        list.push({ kind: 'action', value: 'sign-out', label: out ? labelOf(out) : t('menu.sign_out') });
        return list;
    };
    return (
        <Menu
            trigger={props.trigger}
            label={props.label}
            triggerClass="button ghost account-button"
            native={false}
            entries={entries()}
            openOnMount={props.opened}
            pendingLabel={t('web.pending')}
            onChoice={(_, id) => {
                if (id === props.me.active_profile_id) return;
                switchProfile(id).then(
                    () => notify({ title: t('web.account.switched'), kind: 'success' }),
                    (e) => notify({ title: problemText(e), kind: 'error' }),
                );
            }}
            onAction={async (value) => {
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
