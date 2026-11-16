/**
 * Settings → Notifications (the `notify.settings` block): the account's email
 * switches, then each kind of notification with a switch per channel (on site,
 * email, push), grouped as UNA groups them. Drawn like NEO's notification
 * settings for UNA (`components/elements/notifications-settings.js`): group
 * headings and switches, here in one table with a column per channel. Each
 * switch saves at once (`PUT /me/notification-settings`, `PATCH /me`).
 */
import { useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { Text } from 'app/design/typography';
import { Row, View } from 'app/design/view';
import Switch from 'app/ui/atoms/switcher';
import { playCue } from 'app/lib/sound';
import { rs, type BlockData, type Schema } from 'app/lib/una-rs/client';
import { unaRsRequest } from 'app/lib/una-rs/http';
import { SwitchSaves, cellKey, cellOf, mergeFresh, withCell } from 'app/lib/una-rs/notification-settings';
import { useCatalog } from 'app/lib/una-rs/use-catalog';

type Setting = Schema<'NotificationSetting'>;
type ChannelSetting = Schema<'ChannelSetting'>;
type Channel = Schema<'Channel'>;
type Group = Schema<'NotificationGroup'>;
type EmailSwitch = 'email_notifications' | 'email_news';

const CHANNELS: Channel[] = ['in_app', 'email', 'push'];
const GROUPS: Group[] = ['personal', 'following', 'context', 'other'];

/** English until the catalog has arrived (`notify.channel.*`, `notify.group.*`). */
const CHANNEL_WORDS: Record<Channel, string> = { in_app: 'On site', email: 'Email', push: 'Push' };
const GROUP_WORDS: Record<Group, string> = {
    personal: 'Activity related to you',
    following: 'Activity by members and in discussions you follow',
    context: 'Activity in spaces (groups, events, etc.) you follow',
    other: 'Other activity',
};

/** `social.comment` → its label key, `social.notification.comment.label`. */
function labelKey(kind: string): string {
    const dot = kind.indexOf('.');
    return `${kind.slice(0, dot)}.notification.${kind.slice(dot + 1)}.label`;
}

const ME = ['una-rs', 'me'];

export function NotificationSettingsView({ data }: { data: BlockData['notify.settings'] }) {
    const { t } = useTranslation();
    const messages = useCatalog();
    const qc = useQueryClient();
    const [settings, setSettings] = useState<Setting[]>(data);
    const [failed, setFailed] = useState(false);
    // Switches save at once and their answers come back in any order: each
    // answer changes only its own switch, and only while it's the newest.
    const [cellSaves] = useState(() => new SwitchSaves<ChannelSetting>());
    const [emailSaves] = useState(() => new SwitchSaves<boolean>());
    const refreshes = useRef(0);
    const [emails, setEmails] = useState<Partial<Record<EmailSwitch, boolean>>>({});
    const me = useQuery(ME, async () => (await unaRsRequest<Schema<'Me'>>('/api/v1/me')).body);
    const account = me.data?.account;
    const word = (key: string, english: string) => messages[key] ?? t(english);
    const email = (name: EmailSwitch) => emails[name] ?? account?.[name] ?? false;

    const toggle = async (kind: string, channel: Channel, enabled: boolean) => {
        const shown = cellOf(settings, kind, channel);
        if (!shown) return;
        const key = cellKey(kind, channel);
        const ticket = cellSaves.begin(key, shown);
        setFailed(false);
        setSettings((list) => withCell(list, kind, channel, { ...shown, enabled, chosen: true }));
        const r = await rs().PUT('/api/v1/me/notification-settings', { body: { changes: [{ kind, channel, enabled }] } });
        const saved = r.data ? cellOf(r.data, kind, channel) : undefined;
        const show = cellSaves.end(key, ticket, saved);
        if (show) setSettings((list) => withCell(list, kind, channel, show.value));
        if (!saved) {
            setFailed(true);
            playCue('error');
        }
    };

    const setEmail = async (name: EmailSwitch, value: boolean) => {
        const ticket = emailSaves.begin(name, email(name));
        setFailed(false);
        setEmails((e) => ({ ...e, [name]: value }));
        const r = await rs().PATCH('/api/v1/me', { body: name === 'email_news' ? { email_news: value } : { email_notifications: value } });
        const show = emailSaves.end(name, ticket, r.data?.[name]);
        if (show) setEmails((e) => ({ ...e, [name]: show.value }));
        if (!r.data) {
            setFailed(true);
            playCue('error');
            return;
        }
        const updated = r.data;
        qc.setQueryData<Schema<'Me'> | null>(ME, (old) => (old ? { ...old, account: { ...old.account, [name]: updated[name] } } : old));
        if (name !== 'email_notifications') return;
        // What goes out by email depends on the switch: read the list again,
        // keeping the switches still being saved as they are shown.
        const refresh = ++refreshes.current;
        const fresh = await rs().GET('/api/v1/me/notification-settings');
        if (fresh.data && refresh === refreshes.current) {
            const next = fresh.data;
            setSettings((list) => mergeFresh(list, next, (key) => cellSaves.pending(key)));
        }
    };

    const shown = CHANNELS.filter((c) => settings.some((s) => s.channels.some((x) => x.channel === c)));
    const emailOff = !!account && !email('email_notifications');
    // Nothing takes push until the app has registered a device.
    const pushOff = shown.includes('push') && !settings.some((s) => s.channels.some((c) => c.channel === 'push' && c.reachable));
    const disabled = (c: Channel) => (c === 'email' && emailOff) || (c === 'push' && pushOff);

    return (
        <View className="gap-5">
            {account && (
                <View className="gap-1">
                    <Text className="text-popover-foreground text-sm font-semibold py-1">{word('notify.settings.emails', 'Emails')}</Text>
                    <SwitchRow
                        label={word('notify.settings.email_notifications', 'Email me about activity')}
                        value={email('email_notifications')}
                        onChange={(v) => void setEmail('email_notifications', v)}
                    />
                    <SwitchRow
                        label={word('notify.settings.email_news', 'News and announcements from the site')}
                        value={email('email_news')}
                        onChange={(v) => void setEmail('email_news', v)}
                    />
                    {!account.email_verified && (
                        <Text className="text-xs text-muted-foreground">{word('notify.settings.email_unconfirmed', 'Confirm your email address to get notifications by email.')}</Text>
                    )}
                </View>
            )}
            {GROUPS.map((group) => {
                const rows = settings.filter((s) => s.group === group);
                if (!rows.length) return null;
                return (
                    <View key={group} className="gap-0.5">
                        <Row className="items-end gap-2 py-1">
                            <Text className="flex-1 min-w-0 text-popover-foreground text-sm font-semibold">
                                {word(`notify.group.${group}`, GROUP_WORDS[group])}
                            </Text>
                            {shown.map((c) => (
                                <Text key={c} className="w-12 sm:w-16 text-center text-xs text-muted-foreground">
                                    {word(`notify.channel.${c}`, CHANNEL_WORDS[c])}
                                </Text>
                            ))}
                        </Row>
                        {rows.map((s) => {
                            const label = messages[labelKey(s.kind)] ?? s.kind;
                            return (
                                <Row key={s.kind} className="items-center gap-2 py-1.5">
                                    <Text className="flex-1 min-w-0 text-sm text-popover-foreground">{label}</Text>
                                    {shown.map((c) => {
                                        const setting = s.channels.find((x) => x.channel === c);
                                        return (
                                            <View key={c} className="w-12 sm:w-16 items-center">
                                                {setting ? (
                                                    <Switch
                                                        size="small"
                                                        value={setting.enabled}
                                                        disabled={disabled(c)}
                                                        label={`${label}: ${word(`notify.channel.${c}`, CHANNEL_WORDS[c])}`}
                                                        onValueChange={(v) => void toggle(s.kind, c, v)}
                                                    />
                                                ) : null}
                                            </View>
                                        );
                                    })}
                                </Row>
                            );
                        })}
                    </View>
                );
            })}
            {(emailOff || pushOff) && (
                <View className="gap-1">
                    {emailOff && (
                        <Text className="text-xs text-muted-foreground">
                            {word('notify.settings.email_off', 'Notification emails are off for your account, so none of these go out by email.')}
                        </Text>
                    )}
                    {pushOff && (
                        <Text className="text-xs text-muted-foreground">{word('notify.settings.push_none', 'Push notifications start once you allow them in the app.')}</Text>
                    )}
                </View>
            )}
            {failed && <Text accessibilityRole="alert" className="text-sm text-destructive-text">{t('Something went wrong. Try again.')}</Text>}
        </View>
    );
}

function SwitchRow({ label, value, onChange }: { label: string; value: boolean; onChange: (value: boolean) => void }) {
    return (
        <Row className="items-center gap-2 py-1.5">
            <Text className="flex-1 min-w-0 text-sm text-popover-foreground">{label}</Text>
            <View className="w-12 sm:w-16 items-center">
                <Switch size="small" value={value} label={label} onValueChange={onChange} />
            </View>
        </Row>
    );
}
