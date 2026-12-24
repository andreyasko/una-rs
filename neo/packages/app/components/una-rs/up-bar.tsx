/**
 * The `una_rs_up` element: an item's way back (docs/list-navigation.md in una-rs). The places the
 * item is in come from the server (`ResolvedPage.up`, nearest last), each with its icon, so every client draws the same.
 *
 * On a native screen pushed onto a tab's stack the header's own back button and the swipe go back, and
 * the bar shows the places alone. A place that is the page right under the item (the list whose page
 * modal it opened in, or the screen under it on the stack) returns to it, so the list is as the reader
 * left it rather than a second copy in its first order. Opened with nothing
 * under it (a link from outside, a notification), its back arrow turns the screen into the nearest
 * place. On the web Back goes back in history when the reader came from inside the app, so the list
 * is as they left it, and to the nearest place otherwise. A phone shows the nearest place alone.
 */
import { Platform } from 'react-native';
import { useTranslation } from 'react-i18next';
import { Text } from 'app/design/typography';
import { Pressable, Row } from 'app/design/view';
import { useIsPushedScreen } from 'app/context/tab-chrome';
import { useRouter } from 'app/lib/hooks/router';
import { useScreenBelow } from 'app/lib/una-rs/screen-below';
import { useListAddress } from 'app/lib/una-rs/list-address';
import type { Schema } from 'app/lib/una-rs/client';
import { lucide } from 'app/lib/una-rs/icons';
import Link from 'app/ui/atoms/link';
import { Icon } from 'app/ui/atoms/icon';

type Crumb = Schema<'HeaderBreadcrumb'>;

/** The address the web app was opened at: Back stays in the app once the reader has moved from it. */
/** A path without its query: a list's place is the same whatever order or filter it shows. */
const bare = (path: string) => path.split('?')[0] ?? path;

const OPENED_AT = Platform.OS === 'web' && typeof window !== 'undefined' ? window.location.href : null;

export default function RsUpBar({ data }: { data: { up?: Crumb[] } }) {
    const { t } = useTranslation();
    const router = useRouter() as { back: () => void; push: (href: string) => void };
    const address = useListAddress();
    const pushed = useIsPushedScreen();
    const below = useScreenBelow();
    const up = data.up ?? [];
    if (!up.length) return null;
    const nearest = up[up.length - 1]?.path ?? '/';
    const web = Platform.OS === 'web';
    const name = (c: Crumb) => (
        <Row className="items-center gap-2 min-w-0">
            {!!c.icon && <Icon icon={lucide(c.icon)} size={16} className="text-muted-foreground" />}
            <Text className="shrink text-sm font-medium text-muted-foreground" numberOfLines={1}>
                {c.label || (c.label_key ? t(c.label_key) : '')}
            </Text>
        </Row>
    );
    const back = () => {
        if (web) {
            if (OPENED_AT !== null && window.location.href !== OPENED_AT) router.back();
            else router.push(nearest);
        } else if (below !== null && below.path === bare(nearest)) {
            below.go();
        } else {
            address.go(nearest);
        }
    };
    return (
        <Row className="items-center gap-2 px-4 sm:px-0 min-h-11" accessibilityRole="navigation" aria-label={t('Breadcrumb')}>
            {(web || !pushed) && (
                <Pressable onPress={back} accessibilityRole="link" accessibilityLabel={t('Back')} hitSlop={8} className="h-9 w-9 items-center justify-center rounded-full web:hover:bg-button-hover">
                    <Icon icon="ChevronLeft" size={18} className="text-muted-foreground" />
                </Pressable>
            )}
            {up.map((c, i) => {
                const last = i === up.length - 1;
                return (
                    <Row key={`${i}:${c.path}`} className={`items-center gap-2 min-w-0 ${last ? 'flex' : 'hidden sm:flex'}`}>
                        {i > 0 && <Text className="text-sm text-muted-foreground hidden sm:flex">/</Text>}
                        {below !== null && below.path === bare(c.path ?? '/') ? (
                            <Pressable onPress={below.go} accessibilityRole="link" hitSlop={8}>
                                {name(c)}
                            </Pressable>
                        ) : (
                            <Link href={c.path ?? '/'} mode="plain">
                                {name(c)}
                            </Link>
                        )}
                    </Row>
                );
            })}
        </Row>
    );
}
