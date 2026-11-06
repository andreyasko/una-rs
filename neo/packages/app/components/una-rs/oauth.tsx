/**
 * The page an app opens to have people sign in with this site (OAuth 2 with
 * PKCE): which app asks, and Allow or Deny. una-rs checks the app and where
 * it goes back to, then says where to send the browser.
 */
import { useState } from 'react';
import { Linking, Platform } from 'react-native';
import { useTranslation } from 'react-i18next';
import { useQuery } from '@tanstack/react-query';
import { NeoButton } from 'app/design/controls';
import { Text } from 'app/design/typography';
import { Row, View } from 'app/design/view';
import { BlockWrapper as JsBlockWrapper } from 'app/components/block-wrapper';
import { useCurrentUser } from 'app/context/user';
import Link from 'app/ui/atoms/link';
import { getPath, rs, type Schema } from 'app/lib/una-rs/client';

const BlockWrapper = JsBlockWrapper as React.ComponentType<Record<string, any>>;

/** What the app put in the page's URL. */
export type OAuthAsk = Record<string, string>;

export default function RsOAuth({ data }: { data: { ask: OAuthAsk; path: string } }) {
    const { t } = useTranslation();
    const { currentUser } = useCurrentUser();
    const ask = data.ask;
    const [failed, setFailed] = useState(false);
    const [busy, setBusy] = useState(false);
    const client = useQuery({
        queryKey: ['una-rs', 'oauth-client', ask.client_id],
        queryFn: () => getPath<Schema<'OAuthClientInfo'>>(`/api/v1/oauth/clients/${encodeURIComponent(ask.client_id ?? '')}`),
        enabled: !!ask.client_id,
        retry: false,
    });
    const answer = async (deny: boolean) => {
        setBusy(true);
        const { data: result } = await rs().POST('/api/v1/oauth/authorize', {
            body: {
                client_id: ask.client_id ?? '',
                redirect_uri: ask.redirect_uri ?? '',
                code_challenge: ask.code_challenge ?? '',
                code_challenge_method: ask.code_challenge_method ?? '',
                state: ask.state ?? null,
                deny,
            },
        });
        setBusy(false);
        if (!result) return setFailed(true);
        if (Platform.OS === 'web') window.location.assign(result.redirect_to);
        else void Linking.openURL(result.redirect_to);
    };
    const usable = ask.response_type === 'code' && !!client.data && !failed;
    let body: React.ReactNode;
    if (client.isLoading) {
        body = null;
    } else if (!usable) {
        body = <Text className="text-base text-foreground">{t('This app can’t sign in here.')}</Text>;
    } else if (!currentUser) {
        body = (
            <View className="gap-3">
                <Text className="text-base text-foreground">{t('{{name}} wants you to sign in.', { name: client.data!.name })}</Text>
                <Link href={`/login?${new URLSearchParams({ next: data.path })}`}>
                    <Text className="text-base text-accent-foreground">{t('Log in to continue')}</Text>
                </Link>
            </View>
        );
    } else {
        body = (
            <View className="gap-4">
                <Text className="text-base text-foreground">
                    {t('Let {{name}} use your account as {{profile}}?', { name: client.data!.name, profile: currentUser.display_name })}
                </Text>
                <Text className="text-sm text-muted-foreground">
                    {t('It can see and do what you can. You can sign it out from your sessions.')}
                </Text>
                <Row className="gap-2">
                    <NeoButton style="borderedProminent" label={t('Allow')} disabled={busy} onPress={() => void answer(false)} />
                    <NeoButton style="bordered" label={t('Deny')} disabled={busy} onPress={() => void answer(true)} />
                </Row>
            </View>
        );
    }
    return (
        <BlockWrapper block={{ id: 'rs-oauth', designbox_id: 11, title: t('Sign in with this site') }}>
            {body}
        </BlockWrapper>
    );
}
