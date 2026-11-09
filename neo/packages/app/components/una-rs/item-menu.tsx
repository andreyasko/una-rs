/**
 * A feed item's "…" menu, as UNA's timeline manage menu
 * (`bx_timeline_menu_item_manage`, NEO's `MenuManage` in feed-item-parts.js):
 * pin, stick and promote with their undos, edit, delete, mute the author and
 * report, each where the viewer may.
 */
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useQueryClient } from '@tanstack/react-query';
import { Modal, NeoButton } from 'app/design/controls';
import { Text } from 'app/design/typography';
import { View } from 'app/design/view';
import DropdownMenu from 'app/ui/atoms/dropdown-menu';
import { useCurrentUser } from 'app/context/user';
import { useRouter } from 'app/lib/hooks/router';
import { lazyComponent } from 'app/lib/lazy-component';
import { playCue } from 'app/lib/sound';
import { paths, rs, type Schema } from 'app/lib/una-rs/client';
import { refreshLists, removeCached } from 'app/lib/una-rs/actions';
import { unaRsRequest } from 'app/lib/una-rs/http';

const FeedComposer = lazyComponent(() => import('./feed-composer'), { name: 'FeedComposer' });

const REASONS = ['spam', 'abuse', 'harassment', 'sexual', 'violence', 'illegal', 'misinformation', 'other'] as const;
const REASON_LABELS: Record<(typeof REASONS)[number], string> = {
    spam: 'Spam',
    abuse: 'Abuse',
    harassment: 'Harassment',
    sexual: 'Sexual content',
    violence: 'Violence',
    illegal: 'Something illegal',
    misinformation: 'False information',
    other: 'Something else',
};

type Item = { id: string; name: string; title: string; icon: string };

export function ItemMenu({ activity, onGone }: { activity: Schema<'Activity'>; onGone: () => void }) {
    const { t } = useTranslation();
    const qc = useQueryClient();
    const router = useRouter();
    const { currentUser } = useCurrentUser() as { currentUser: any };
    const [editing, setEditing] = useState(false);
    const [reporting, setReporting] = useState(false);
    const [reported, setReported] = useState(false);
    if (!currentUser) return null;

    const object = activity.object;
    const me = String(currentUser.id);
    const author = object.author ?? (object.anonymous ? null : activity.actor);
    const own = author?.id === me;
    const staff = !!currentUser.staff;
    const feedPost = object.kind === 'feed_post';
    const refresh = () => refreshLists(qc, (e) => e.includes('/feeds/') || e.includes('/timeline'));

    const items: Item[] = [];
    const add = (name: string, title: string, icon: string) => items.push({ id: name, name, title: t(title), icon });
    // The timeline's profile pins on it; staff anywhere (a group's moderators too, which una-rs checks).
    if (activity.owner_id === me || staff) add(activity.pinned ? 'unpin' : 'pin', activity.pinned ? 'Unpin' : 'Pin', activity.pinned ? 'PinOff' : 'Pin');
    if (staff) {
        add(activity.sticky ? 'unstick' : 'stick', activity.sticky ? 'Unstick' : 'Stick', 'ArrowUpToLine');
        add(activity.promoted ? 'unpromote' : 'promote', activity.promoted ? 'Unpromote' : 'Promote', 'Megaphone');
    }
    if (object.viewer?.can_edit && activity.verb === 'posted') add('edit', 'Edit', 'Pencil');
    if (feedPost && object.viewer?.can_delete && activity.verb === 'posted') add('delete', 'Delete', 'Trash2');
    if (author && !own) items.push({ id: 'mute', name: 'mute', title: t('Mute {{name}}', { name: author.display_name }), icon: 'VolumeX' });
    if (!own && !reported) add('report', 'Report', 'Flag');
    if (!items.length) return null;

    const toggle = async (path: '/pin' | '/stick' | '/promote', on: boolean) => {
        const r = await unaRsRequest(`/api/v1/activities/${activity.id}${path}`, { method: on ? 'POST' : 'DELETE' });
        playCue(r.status < 300 ? 'success' : 'error', { emphasis: 'subtle' });
        if (r.status < 300) refresh();
    };

    const onSelect = async (item: Item) => {
        switch (item.name) {
            case 'pin':
            case 'unpin':
                return toggle('/pin', item.name === 'pin');
            case 'stick':
            case 'unstick':
                return toggle('/stick', item.name === 'stick');
            case 'promote':
            case 'unpromote':
                return toggle('/promote', item.name === 'promote');
            case 'edit':
                // A feed post is edited here; other kinds on their own edit page.
                if (feedPost) setEditing(true);
                else router.push(paths.edit(paths.item(object.kind, object.id)));
                return;
            case 'delete': {
                const { error } = await rs().DELETE('/api/v1/feed-posts/{id}', { params: { path: { id: object.id } } });
                if (error) return playCue('error');
                removeCached(qc, object.id);
                onGone();
                return;
            }
            case 'mute': {
                const r = await unaRsRequest(`/api/v1/profiles/${author!.id}/mute`, { method: 'POST' });
                playCue(r.status < 300 ? 'success' : 'error', { emphasis: 'subtle' });
                if (r.status < 300) refresh();
                return;
            }
            case 'report':
                setReporting(true);
                return;
        }
    };

    const report = async (reason: (typeof REASONS)[number]) => {
        const r = await rs().POST('/api/v1/content/{id}/report', { params: { path: { id: object.id } }, body: { reason } });
        playCue(r.error ? 'error' : 'success', { emphasis: 'subtle' });
        setReporting(false);
        setReported(true);
    };

    return (
        <>
            <View className="flex-none" aria-label={t('Manage menu')}>
                <DropdownMenu
                    mode="popup"
                    items={items}
                    onSelect={(item: Item) => void onSelect(item)}
                    buttonProps={{
                        style: 'borderless',
                        controlSize: 'small',
                        borderShape: 'circle',
                        image: 'Ellipsis',
                        accessibilityLabel: t('More options'),
                    }}
                />
            </View>
            <Modal onVisible={editing} onClose={() => setEditing(false)} title={t('Edit')} maxWidth="max-w-2xl">
                {editing ? (
                    <FeedComposer edit={{ id: object.id, text: object.card.text ?? '' }} onPosted={() => setEditing(false)} />
                ) : null}
            </Modal>
            <Modal onVisible={reporting} onClose={() => setReporting(false)} title={t('Report')} maxWidth="max-w-md">
                <View className="gap-2">
                    <Text className="text-sm text-muted-foreground">{t('What is wrong with it?')}</Text>
                    {REASONS.map((reason) => (
                        <NeoButton key={reason} style="bordered" width="fill" align="start" label={t(REASON_LABELS[reason])} onPress={() => void report(reason)} />
                    ))}
                </View>
            </Modal>
        </>
    );
}
