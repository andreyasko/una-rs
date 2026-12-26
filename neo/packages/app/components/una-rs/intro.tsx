/**
 * A landing's opening words: the picture, the title and the slogan. una-rs's
 * Intro block (`layout.intro`, on the guests' landing at `/home`) and the
 * splash before Home (`./splash.tsx`) both draw them, in the viewer's language.
 */
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { NeoButtonLink } from 'app/design/controls';
import { H1, Text } from 'app/design/typography';
import { Row, View } from 'app/design/view';
import Illustration from 'app/ui/molecules/content/illustration';
import { introAction, introWords } from 'app/lib/una-rs/intro';
import { useCatalog } from 'app/lib/una-rs/use-catalog';
import type { Schema } from 'app/lib/una-rs/client';

type Words = { title: string; slogan: string; translations?: Record<string, { title: string; slogan: string }> | null };

/** The picture, the title and the slogan, in the viewer's language; `children` go under them. */
export function IntroText({ intro, illustration, children }: { intro: Words; illustration: boolean; children?: ReactNode }) {
    const { i18n } = useTranslation();
    const { title, slogan } = introWords(intro, i18n.language || '');
    return (
        <View className="items-center lg:items-start gap-6 my-auto flex-auto w-full">
            {illustration && (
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
            {children}
        </View>
    );
}

/**
 * The `layout.intro` block: the landing's words beside the sign-in form, which una-rs shows
 * guests only. A member gets the way to their dashboard where a guest has the form. The picture
 * is the shapes also where the site chose the web app's phone.
 */
export function IntroView({ data }: { data: Schema<'IntroBlockData'> }) {
    const messages = useCatalog();
    const { i18n } = useTranslation();
    const action = introAction(data, i18n.language || '');
    return (
        <View className="py-4 sm:py-6 lg:py-12">
            <IntroText intro={data} illustration={data.illustration}>
                {(action || data.signed_in) && (
                    <Row className="justify-center lg:justify-start flex-wrap gap-2">
                        {action && <NeoButtonLink href={action.href} style="borderedProminent" label={action.label} />}
                        {data.signed_in && (
                            <NeoButtonLink href="/dashboard" style={action ? 'bordered' : 'borderedProminent'} label={messages['menu.dashboard'] ?? 'Dashboard'} />
                        )}
                    </Row>
                )}
            </IntroText>
        </View>
    );
}
