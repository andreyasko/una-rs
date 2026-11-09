/**
 * The `una_rs_splash` element: what a guest sees instead of the home page
 * when una-rs sends `splash` with it. The same layout as NEO's splash for
 * UNA (`ui/molecules/sections/splash.js`), with the words and switches
 * from una-rs's splash settings and the una-rs sign-in form. It sits in the
 * page shell, whose footer it keeps (NEO's own splash replaces the shell
 * and draws one itself).
 */
import { useTranslation } from 'react-i18next';
import { H1, Text } from 'app/design/typography';
import { Row, View } from 'app/design/view';
import Link from 'app/ui/atoms/link';
import Illustration from 'app/ui/molecules/content/illustration';
import { PageHeaderOptions } from 'app/ui/molecules/header/options';
import { appSetting } from 'app/lib/util';
import { BlockWrapper } from 'app/components/block-wrapper';
import Block from 'app/components/block';
import type { PageElement } from 'app/lib/util/page-data';
import type { Schema } from 'app/lib/una-rs/client';
import { RsSignInForm } from './form';

/** The splash, with the home page's sign-in form block (`lib/una-rs/page.ts`). */
type Splash = Schema<'Splash'> & { sign_in_block?: PageElement | null };

/** The words in the viewer's language (`pt-BR`, then `pt`), or the default ones. */
function words(splash: Splash, language: string) {
    const translations = splash.translations ?? {};
    return translations[language] ?? translations[language.split('-')[0] ?? ''] ?? { title: splash.title, slogan: splash.slogan };
}

export default function RsSplash({ data }: { data: Splash }) {
    const { t, i18n } = useTranslation();
    const { title, slogan } = words(data, i18n.language || '');
    return (
        <View className="flex-auto">
            <PageHeaderOptions band={false} showTitle={false} />
            <View className={`flex-auto items-center justify-center lg:flex-row p-4 sm:p-6 lg:p-12 gap-6 lg:gap-12 w-full mx-auto ${appSetting('layout', 'max_width_landing')}`}>
                <View className="items-center lg:items-start gap-6 my-auto flex-auto w-full">
                    {data.illustration && (
                        <View className="h-48 w-48">
                            <Illustration name="splash" />
                        </View>
                    )}
                    <H1 isfirst islast className="text-center lg:text-start" fontFamily="font-title">
                        {title}
                    </H1>
                    {!!slogan && (
                        <Text accessibilityRole="text" className="max-w-3xl text-secondary-foreground text-center lg:text-start text-base sm:text-lg text-pretty">
                            {slogan}
                        </Text>
                    )}
                </View>
                {(data.sign_in || data.sign_up) && (
                    <View className="w-full max-w-md gap-6">
                        {/* The home page's sign-in form block, with its design, as UNA's splash shows its
                            Log in block. A server without that block: the form in a titled block. */}
                        {data.sign_in && data.sign_in_block && (
                            <Block uri="/" block={data.sign_in_block} extraProps={{ splash: true }} />
                        )}
                        {data.sign_in && !data.sign_in_block && (
                            <BlockWrapper block={{ id: 'rs-splash-sign-in', designbox_id: 11, title: t('Log in') }}>
                                <RsSignInForm signUp={false} compact />
                            </BlockWrapper>
                        )}
                        {data.sign_in && (
                            <Row className="justify-center">
                                <Link variant="accent" size="md" href="/forgot-password">
                                    {t('Forgot password?')}
                                </Link>
                            </Row>
                        )}
                        {data.sign_up && (
                            <Row className="mx-auto gap-1 justify-center items-center text-center">
                                <Text className="text-secondary-foreground text-base" accessibilityRole="text">
                                    {t('splash_page_login2')}
                                </Text>
                                <Link variant="accent" size="md" href="/register" haptics="Medium">
                                    {t('splash_page_new_account')}
                                </Link>
                            </Row>
                        )}
                    </View>
                )}
            </View>
        </View>
    );
}
