/**
 * Settings → Sessions: where the account is signed in, newest first, each with
 * a way to sign it out (`DELETE /me/sessions/{id}`). This device can't be
 * signed out here; the account menu's Sign out does that.
 */
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { NeoButton } from 'app/design/controls';
import { Text } from 'app/design/typography';
import { Row, View } from 'app/design/view';
import { Icon } from 'app/ui/atoms/icon';
import ElementTime from 'app/ui/atoms/time';
import { playCue } from 'app/lib/sound';
import { unix, type Schema } from 'app/lib/una-rs/client';
import { unaRsRequest } from 'app/lib/una-rs/http';
import { RsBadge } from './common';

type Session = Schema<'SessionSummary'>;

/** "Chrome on macOS" from a user agent; the app's own sessions say so. */
function deviceName(session: Session): string {
    if (session.kind === 'native') return 'App';
    const ua = session.user_agent ?? '';
    const browser = /Edg\//.test(ua)
        ? 'Edge'
        : /Firefox\//.test(ua)
          ? 'Firefox'
          : /Chrome\//.test(ua)
            ? 'Chrome'
            : /Safari\//.test(ua)
              ? 'Safari'
              : '';
    const os = /iPhone|iPad/.test(ua)
        ? 'iOS'
        : /Android/.test(ua)
          ? 'Android'
          : /Mac OS X/.test(ua)
            ? 'macOS'
            : /Windows/.test(ua)
              ? 'Windows'
              : /Linux/.test(ua)
                ? 'Linux'
                : '';
    if (browser && os) return `${browser} · ${os}`;
    return browser || os || 'Browser';
}

export function SessionsView({ data }: { data: Session[] }) {
    const { t } = useTranslation();
    const [sessions, setSessions] = useState(data);
    const [busy, setBusy] = useState('');
    const [failed, setFailed] = useState(false);

    const signOut = async (id: string) => {
        setBusy(id);
        setFailed(false);
        const r = await unaRsRequest(`/api/v1/me/sessions/${id}`, { method: 'DELETE' });
        setBusy('');
        if (r.status < 300) {
            playCue('success', { emphasis: 'subtle' });
            setSessions((list) => list.filter((s) => s.id !== id));
        } else {
            playCue('error');
            setFailed(true);
        }
    };

    if (!sessions.length) return <Text className="py-4 text-sm text-muted-foreground">{t('Nothing here yet.')}</Text>;
    return (
        <View className="gap-1">
            {sessions.map((session) => (
                <Row key={session.id} className="items-center gap-3 py-2">
                    <View className="h-10 w-10 items-center justify-center rounded-full bg-button">
                        <Icon icon={session.kind === 'native' ? 'Smartphone' : 'Monitor'} size={20} className="text-foreground" />
                    </View>
                    <View className="flex-1 min-w-0 gap-0.5">
                        <Row className="items-center gap-2 flex-wrap">
                            <Text className="font-medium text-card-foreground">{t(deviceName(session))}</Text>
                            {session.current && <RsBadge>{t('This device')}</RsBadge>}
                        </Row>
                        <Row className="items-center gap-1 flex-wrap">
                            {!!session.ip && <Text className="text-xs text-muted-foreground">{session.ip + ' ·'}</Text>}
                            <ElementTime ts={unix(session.last_seen_at)} addClassName="text-xs text-muted-foreground" />
                        </Row>
                    </View>
                    {!session.current && (
                        <NeoButton
                            style="bordered"
                            role="destructive"
                            controlSize="small"
                            label={t('Sign out')}
                            loading={busy === session.id}
                            disabled={!!busy}
                            onPress={() => void signOut(session.id)}
                        />
                    )}
                </Row>
            ))}
            {failed && <Text accessibilityRole="alert" className="text-sm text-destructive-text">{t('Something went wrong. Try again.')}</Text>}
        </View>
    );
}
