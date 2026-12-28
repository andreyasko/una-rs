/**
 * The sidebar's Create menu: what a member can make, from the site's add
 * menu (`GET /layout/navigation`'s `add`, UNA's Plus menu), each item with
 * its icon, leading to its form, beside the sidebar. Loaded when its button is hovered,
 * focused or pressed (create.tsx, `OnIntent`), so the first view carries none
 * of it. A choice is a link: it goes to its form as any link does.
 */
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { navigation } from '../app/navigation';
import { Menu, type MenuEntry } from '../ui/menu';
import type { Opened } from './intent';
import { Icon } from './icon';
import { hrefOf, labelOf, usable } from './links';

export function CreateMenu(props: { trigger: JSX.Element; label: string; opened?: Opened }): JSX.Element {
    const entries = (): MenuEntry[] =>
        (navigation()?.add?.items ?? []).filter(usable).flatMap((link): MenuEntry[] => {
            const href = hrefOf(link);
            return href ? [{ kind: 'link', href, label: labelOf(link), icon: () => <Icon name={link.icon} /> }] : [];
        });
    return (
        <Menu
            trigger={props.trigger}
            label={props.label}
            triggerClass="u-tab nav-item rail-create"
            popupClass="ui-menu-create"
            native={false}
            entries={entries()}
            openOnMount={props.opened}
            pendingLabel={t('web.pending')}
            side="end"
            align="start"
        />
    );
}
