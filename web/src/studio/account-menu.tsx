/**
 * Studio-scoped operator account menu (Security & 2FA, Back to site, Sign out).
 * Keeps operator chrome separate from member feeds and profile switching.
 */
import type { JSX } from '@solidjs/web';
import type { Me } from '../app/api';
import { signOut } from '../app/auth';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { useNavigate } from '../app/router';
import type { Opened } from '../frame/intent';
import { Glyph } from '../ui/glyphs';
import { Menu, type MenuEntry } from '../ui/menu';

export function StudioAccountMenu(props: { me: Me; trigger: JSX.Element; label: string; opened: Opened }): JSX.Element {
    const navigate = useNavigate();
    const entries = (): MenuEntry[] => [
        { kind: 'link', href: '/', label: t('web.studio.back_to_site'), icon: () => <Glyph name="arrow-left" size={18} /> },
        { kind: 'link', href: '/settings/security', label: t('web.studio.account_security'), icon: () => <Glyph name="shield" size={18} /> },
        { kind: 'separator' },
        { kind: 'action', value: 'sign-out', label: t('menu.sign_out'), icon: () => <Glyph name="log-out" size={18} />, destructive: true },
    ];
    return (
        <Menu
            trigger={props.trigger}
            label={props.label}
            triggerClass="button ghost account-button"
            entries={entries()}
            openOnMount={props.opened}
            pendingLabel={t('web.pending')}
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
