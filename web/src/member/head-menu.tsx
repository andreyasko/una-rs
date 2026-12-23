/** The last of a header's actions: "…", a menu of what its page's subject can do besides (profiles/header.tsx, groups/header.tsx). */
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { Icon } from '../frame/icon';
import { OnIntent } from '../frame/intent';
import type { MenuEntry } from '../ui/menu';

export function HeadMenu(props: { label: string; size: 'mini' | 'small'; entries: MenuEntry[]; onAction: (value: string) => void }): JSX.Element {
    return (
        // The menu's code (UI SDK's) comes when its button is first pointed at or pressed (frame/intent.tsx).
        <OnIntent
            load={() => import('../ui/menu')}
            arrows
            button={(on) => (
                <button type="button" class={`button ${props.size} icon`} data-ui="menu-trigger" aria-haspopup="menu" aria-expanded="false" aria-label={props.label} {...on}>
                    <Icon name="ellipsis" />
                </button>
            )}
        >
            {(mod, focus) => <mod.Menu trigger={<Icon name="ellipsis" />} label={props.label} triggerClass={`button ${props.size} icon`} entries={props.entries} onAction={props.onAction} openOnMount={focus} pendingLabel={t('web.pending')} />}
        </OnIntent>
    );
}
