/**
 * The account menu in the top bar: the profiles this session can act as (a
 * radio group, when the account has more than one), Studio for those who may
 * open it, and sign-out. Loaded on intent (`OnIntent`), with UI SDK's menu.
 */
import { useNavigate } from '@solidjs/router';
import type { JSX } from '@solidjs/web';
import { Menu, type MenuEntry } from '../ui/menu';
import type { Me } from '../app/api';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { signOut, switchProfile } from '../app/session';
import { canOpenStudio } from '../app/studio-access';
import type { Opened } from './intent';

export function AccountMenu(props: { me: Me; trigger: JSX.Element; label: string; opened: Opened }): JSX.Element {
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
        list.push({ kind: 'link', href: '/', label: t('menu.home') });
        if (canOpenStudio(props.me)) list.push({ kind: 'link', href: '/studio', label: t('menu.studio') });
        list.push({ kind: 'separator' });
        list.push({ kind: 'action', value: 'sign-out', label: t('menu.sign_out') });
        return list;
    };
    return (
        <Menu
            trigger={props.trigger}
            label={props.label}
            triggerClass="bar-button account-button"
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
