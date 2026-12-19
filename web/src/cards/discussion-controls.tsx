/**
 * Interactive browser upgrades for DiscussionList: live flat bx_score ScoreCapsule, and 32px/36px ghost ellipsis MenuRow popup.
 * Lazy-loaded in browser so SSR snapshots stay pure and first-load/takeover stay thin.
 */
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../app/api';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { useNavigate } from '../app/router';
import { ScoreCapsule } from '../social/actions';
import { Menu, type MenuEntry } from '../ui/menu';

export { ScoreCapsule };

/** The page of a list after `cursor`, read from the endpoint the block was filled from; null, with a notice, when it fails. */
export async function moreDiscussions(endpoint: string | null | undefined, cursor: string): Promise<Schemas['Page_Discussion'] | null> {
    if (!endpoint?.startsWith('/api/v1/')) return null;
    const url = new URL(endpoint.slice('/api/v1'.length), 'http://local');
    url.searchParams.set('cursor', cursor);
    try {
        return await get<Schemas['Page_Discussion']>(`${url.pathname}${url.search}`);
    } catch (e) {
        notify({ title: problemText(e), kind: 'error' });
        return null;
    }
}

const Dots = () => (
    <svg viewBox="0 0 24 24" width="16" height="16" fill="currentColor" aria-hidden="true">
        <circle cx="5" cy="12" r="1.6" />
        <circle cx="12" cy="12" r="1.6" />
        <circle cx="19" cy="12" r="1.6" />
    </svg>
);

export function DiscussionRowMenu(props: { id: string; title: string; href: string }): JSX.Element {
    const navigate = useNavigate();
    const openIcon = () => (
        <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="m9 18 6-6-6-6" />
        </svg>
    );
    const linkIcon = () => (
        <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71" />
            <path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71" />
        </svg>
    );
    const items = (): MenuEntry[] => [
        { kind: 'action', value: 'open', icon: openIcon, label: t('web.discussions.open') },
        { kind: 'action', value: 'copy', icon: linkIcon, label: t('web.discussions.copy_link') },
    ];
    const act = (value: string) => {
        if (value === 'open') {
            navigate(props.href);
        } else if (value === 'copy') {
            const url = `${window.location.origin}${props.href}`;
            void navigator.clipboard?.writeText(url).then(
                () => notify({ title: t('web.groups.copied'), kind: 'success' }),
                () => {},
            );
        }
    };
    return (
        <Menu
            label={`${t('web.discussions.actions')}: ${props.title}`}
            trigger={<Dots />}
            triggerClass="button ghost icon small discussion-more"
            entries={items()}
            onAction={act}
            pendingLabel={t('web.pending')}
        />
    );
}
