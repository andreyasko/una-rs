/**
 * Interactive browser upgrades for DiscussionList: Created/Commented segmented sort switcher,
 * live flat bx_score ScoreCapsule, and 32px/36px ghost ellipsis MenuRow popup.
 * Lazy-loaded in browser so SSR snapshots stay pure and first-load/takeover stay thin.
 */
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../app/api';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { useNavigate } from '../app/router';
import { ScoreCapsule } from '../social/actions';
import { Menu, type MenuEntry } from '../ui/menu';
import { Segmented } from '../ui/segmented';

export { ScoreCapsule };

export type DiscussionSort = 'recent' | 'activity';

export async function fetchSortedDiscussions(
    endpoint: string | null | undefined,
    search: string | undefined,
    sort: DiscussionSort,
): Promise<Schemas['Page_Discussion']['items']> {
    const q = new URLSearchParams(search ?? '');
    q.set('sort', sort);
    let base = '/discussions';
    if (endpoint?.startsWith('/api/v1/')) {
        const url = new URL(endpoint, 'http://localhost');
        base = url.pathname.slice('/api/v1'.length);
        for (const [k, v] of url.searchParams.entries()) {
            if (k !== 'sort' && !q.has(k)) q.set(k, v);
        }
    }
    const res = await get<Schemas['Page_Discussion']>(`${base}?${q}`);
    return res.items;
}

const Dots = () => (
    <svg viewBox="0 0 24 24" width="16" height="16" fill="currentColor" aria-hidden="true">
        <circle cx="5" cy="12" r="1.6" />
        <circle cx="12" cy="12" r="1.6" />
        <circle cx="19" cy="12" r="1.6" />
    </svg>
);

export function DiscussionSortBar(props: { sort: DiscussionSort; onChange: (sort: DiscussionSort) => void }): JSX.Element {
    return (
        <div class="discussion-sort-bar" data-ui="discussion-sort">
            <Segmented
                label={t('web.discussions.sort.label')}
                value={props.sort}
                options={[
                    { value: 'recent', label: t('web.discussions.sort.recent') },
                    { value: 'activity', label: t('web.discussions.sort.activity') },
                ]}
                onValueChange={(v) => {
                    if (v === 'recent' || v === 'activity') props.onChange(v);
                }}
            />
        </div>
    );
}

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
