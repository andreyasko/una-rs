/**
 * What a signed-in member sees until their email address is confirmed, when
 * the site requires it: where the link went, a way to send it again, and a
 * way out. Opening the emailed link (`/verify-email?token=`) on this device
 * confirms the address from here, since this screen takes every page.
 */
import { useEffect, useState } from 'react';
import { Platform } from 'react-native';
import { useTranslation } from 'react-i18next';
import { useCurrentUser } from 'app/context/user';
import { NeoButton } from 'app/design/controls';
import { H2, Text } from 'app/design/typography';
import { View } from 'app/design/view';
import { redirectTo, useLocalSearchParams, useRouter } from 'app/lib/hooks/router';
import { unaRsRequest } from 'app/lib/una-rs/http';

/** The emailed link's token, when this is the verify page. */
function useLinkToken(): string {
    const params = useLocalSearchParams() as Record<string, unknown>;
    if (Platform.OS !== 'web') return typeof params.token === 'string' ? params.token : '';
    const url = new URL(typeof params.url === 'string' && params.url ? params.url : '/', 'http://localhost');
    return url.pathname === '/verify-email' ? (url.searchParams.get('token') ?? '') : '';
}

export default function RsConfirmEmail() {
    const { t } = useTranslation();
    const router = useRouter();
    const { currentUser, setCurrentUser } = useCurrentUser();
    const token = useLinkToken();
    const [state, setState] = useState<'idle' | 'sending' | 'sent' | 'confirming' | 'failed'>(token ? 'confirming' : 'idle');

    useEffect(() => {
        if (!token) return;
        let gone = false;
        void unaRsRequest('/api/v1/auth/email/verify', { method: 'POST', body: { token } }).then((result) => {
            if (gone) return;
            if (result.status !== 204) return setState('failed');
            setCurrentUser({ confirmed: true });
            // Web: a full navigation, so pages come again as a member's.
            redirectTo(router, '/');
        });
        return () => {
            gone = true;
        };
    }, [token, router, setCurrentUser]);

    const resend = async () => {
        setState('sending');
        const result = await unaRsRequest('/api/v1/auth/email/resend', { method: 'POST', body: {} });
        setState(result.status < 300 ? 'sent' : 'failed');
    };

    const email = typeof currentUser === 'object' && currentUser ? String(currentUser.email ?? '') : '';
    return (
        <View className="mx-auto w-full max-w-md gap-4 p-6">
            <H2>{t('Confirm your email address')}</H2>
            <Text className="text-base text-foreground">
                {state === 'confirming'
                    ? t('Confirming…')
                    : email
                      ? t('We sent a link to {{email}}. Open it to finish signing up.', { email })
                      : t('We sent you a link. Open it to finish signing up.')}
            </Text>
            {state === 'sent' && <Text accessibilityRole="alert" className="text-sm text-muted-foreground">{t('Sent. Check your inbox.')}</Text>}
            {state === 'failed' && (
                <Text accessibilityRole="alert" className="text-sm text-destructive-text">
                    {token ? t('This link has expired or was already used. Send a new one.') : t('Something went wrong. Try again.')}
                </Text>
            )}
            <NeoButton
                style="borderedProminent"
                label={t('Send the link again')}
                loading={state === 'sending'}
                disabled={state === 'sending' || state === 'confirming'}
                onPress={() => void resend()}
            />
            <NeoButton style="link" label={t('Sign out')} onPress={() => router.push('/logout')} />
        </View>
    );
}
