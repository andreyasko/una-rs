/**
 * The feed's "Create new post" row, as NEO's composer trigger on UNA
 * (`components/elements/multi-post-form.js`): the viewer's avatar, a capsule that
 * opens the post form in a modal, a button that picks photos or videos first,
 * and on tablets and desktops the other things to create (the Plus menu). The
 * form itself (`feed-composer.tsx`) loads only when it opens, so it never
 * holds up the feed.
 */
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useWindowDimensions } from 'react-native';
import { useQuery } from '@tanstack/react-query';
import { Modal, NeoButton } from 'app/design/controls';
import { Text } from 'app/design/typography';
import { Pressable, Row, View } from 'app/design/view';
import { useCurrentUser } from 'app/context/user';
import { useBreakpointName } from 'app/context/measure';
import Profile from 'app/ui/molecules/profile/profile';
import { getBreakpoint, isWeb } from 'app/lib/util';
import { responsiveClasses } from 'app/lib/responsive-classes';
import { usePageChrome } from 'app/ui/molecules/page/page-chrome';
import { useRouter } from 'app/lib/hooks/router';
import { lazyComponent } from 'app/lib/lazy-component';
import { pickLibraryMedia } from 'app/lib/media/pick-media';
import { rsMenu } from 'app/lib/una-rs';
import { menuContent } from 'app/lib/una-rs/page';
import { useCatalog } from 'app/lib/una-rs/use-catalog';
import type { PickedFile } from 'app/lib/una-rs/upload';

const FeedComposer = lazyComponent(() => import('./feed-composer'), { name: 'FeedComposer' });

// As NEO's trigger: text only on phones, fading while pressed; a capsule from tablets up.
const TRIGGER_CLASS = 'flex-1 min-w-0 h-11 justify-center rounded-full active:opacity-50 '
    + 'sm:px-4 sm:bg-button sm:hover:bg-button-hover web:transition-[background-color,opacity] web:duration-150';
const TRIGGER_TEXT_CLASS = 'text-base font-medium tracking-tight text-muted-foreground';

type Opened = { picked: { assets: PickedFile[]; unsupported: number } | null };

export function FeedPostTrigger({ contextId }: { contextId?: string }) {
    const { t } = useTranslation();
    const router = useRouter();
    const { currentUser } = useCurrentUser() as { currentUser: any };
    const { width } = useWindowDimensions();
    const phone = useBreakpointName() === '';
    const messages = useCatalog();
    const [opened, setOpened] = useState<Opened | null>(null);
    // A block's corners: rounded where the page's padding keeps it off the screen's edge.
    const { inset } = usePageChrome();
    const rounded = responsiveClasses('rounded', inset === false ? [] : (inset ?? undefined));
    // The Plus menu's other kinds; on the starting site, `update` is this box itself.
    const { data: menu } = useQuery(['una-rs', 'menu-items', 'add'], () => rsMenu('add'), { enabled: !contextId, staleTime: 60_000 });
    const others = menu ? menuContent(menu, messages).items.filter((item) => item.name !== 'update' && item.link) : [];
    // Native phones leave them out rather than hiding them (see multi-post-form.js).
    const showOthers = !contextId && others.length > 0 && (isWeb || !!getBreakpoint(width));
    if (!currentUser) return null;

    const label = t('Create new ') + t('post');
    const pickFirst = async () => {
        const picked = await pickLibraryMedia(['images', 'videos'], true, true);
        if (picked) setOpened({ picked });
    };

    return (
        <View className={`${rounded} bg-card p-3 shadow-card-outline dark:shadow-card-outline-deep`}>
            <Row className="items-center gap-3 min-w-0">
                <View className="flex-none">
                    <Profile {...currentUser} url_avatar={currentUser.avatar} url={null} displaySize="base" displayType="unit_wo_info" />
                </View>
                <Pressable className={TRIGGER_CLASS} accessibilityRole="button" accessibilityLabel={label} onPress={() => setOpened({ picked: null })}>
                    <Text className={TRIGGER_TEXT_CLASS} numberOfLines={1}>{label}</Text>
                </Pressable>
                <NeoButton
                    style={phone ? 'borderless' : 'bordered'}
                    borderShape="circle"
                    controlSize="regular"
                    image="ImagePlay"
                    tooltip={t('Add Photos or Videos')}
                    accessibilityLabel={t('Add Photos or Videos')}
                    onPress={() => void pickFirst()}
                />
                {showOthers && (
                    <Row className="hidden sm:flex gap-3 flex-none">
                        {others.map((item) => (
                            <NeoButton
                                key={item.name}
                                style="bordered"
                                borderShape="circle"
                                controlSize="regular"
                                image={item.icon}
                                tooltip={item.title}
                                accessibilityLabel={item.title}
                                onPress={() => router.push(item.link)}
                            />
                        ))}
                    </Row>
                )}
            </Row>
            <Modal onVisible={!!opened} onClose={() => setOpened(null)} title={label} maxWidth="max-w-2xl">
                {opened ? <FeedComposer contextId={contextId} picked={opened.picked} onPosted={() => setOpened(null)} /> : null}
            </Modal>
        </View>
    );
}
