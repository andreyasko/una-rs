/** Pieces the una-rs cards and views share: author line, counts, media URLs. */
import { Platform } from 'react-native';
import { useTranslation } from 'react-i18next';
import { Text } from 'app/design/typography';
import { Row, View } from 'app/design/view';
import Image from 'app/ui/atoms/image';
import Html from 'app/ui/atoms/html';
import { Icon } from 'app/ui/atoms/icon';
import ElementTime from 'app/ui/atoms/time';
import Profile from 'app/ui/molecules/profile/profile';
import { UNA_RS_URL } from 'app/config';
import { profileProps, unix, type Schema } from 'app/lib/una-rs/client';

type Media = Schema<'Media'>;

/**
 * A media item's display URL: a resized copy when una-rs has made one (never
 * the original upload, unless no copy exists yet). On web, una-rs's absolute
 * URL becomes a path on this origin, which `proxy.js` forwards.
 */
export function mediaUrl(media: Media | null | undefined, size: 'thumb' | 'medium' | 'large' = 'medium'): string {
    if (!media) return '';
    const variants = media.variants ?? {};
    const url = variants[size]?.url ?? variants.medium?.url ?? variants.thumb?.url ?? media.url;
    if (Platform.OS === 'web' && UNA_RS_URL && url.startsWith(UNA_RS_URL)) return url.slice(UNA_RS_URL.length);
    return url;
}

/** "1 reply" / "3 replies", translatable. */
export function useCount() {
    const { t } = useTranslation();
    return (count: number, one: string, many: string) => t(count === 1 ? one : many, { count });
}

/** Avatar, name and a time, linked to the profile. */
export function RsAuthor({ profile, at, size = 'xs', children }: {
    profile: Schema<'Profile'> | null | undefined;
    at?: string | null;
    size?: 'xs' | 'sm' | 'base';
    children?: React.ReactNode;
}) {
    const { t } = useTranslation();
    const info = children ?? (at ? <ElementTime ts={unix(at)} addClassName="text-xs text-muted-foreground" /> : null);
    if (!profile) {
        return (
            <Row className="items-center gap-2">
                <Text className="text-sm text-muted-foreground">{t('Anonymous')}</Text>
                {info}
            </Row>
        );
    }
    return <Profile {...profileProps(profile)} displayType="unit" displaySize={size} showInfo={info || false} />;
}

/** Comment, reaction and repost counts with icons; zeros are left out. */
export function RsStats({ comments = 0, reactions = 0, reposts = 0 }: { comments?: number; reactions?: number; reposts?: number }) {
    const count = useCount();
    const parts = [
        { icon: 'Heart', value: reactions, label: count(reactions, '{{count}} reaction', '{{count}} reactions') },
        { icon: 'MessageCircle', value: comments, label: count(comments, '{{count}} comment', '{{count}} comments') },
        { icon: 'Repeat2', value: reposts, label: count(reposts, '{{count}} repost', '{{count}} reposts') },
    ].filter((p) => p.value > 0);
    if (!parts.length) return null;
    return (
        <Row className="items-center gap-4">
            {parts.map((p) => (
                <Row key={p.icon} className="items-center gap-1" accessibilityLabel={p.label}>
                    <Icon icon={p.icon} size={14} className="text-muted-foreground" />
                    <Text className="text-xs text-muted-foreground tabular-nums">{p.value}</Text>
                </Row>
            ))}
        </Row>
    );
}

/** An item's attached images, in a grid; other kinds of files are left out for now. */
export function RsGallery({ media }: { media: Media[] | null | undefined }) {
    const images = (media ?? []).filter((m) => m.kind === 'image');
    if (!images.length) return null;
    const single = images.length === 1;
    return (
        <View className="flex-row flex-wrap justify-between gap-y-2">
            {images.map((m) => (
                <View key={m.id} className={`${single ? 'w-full aspect-video' : 'w-[49%] aspect-square'} overflow-hidden rounded-xl bg-muted`}>
                    <Image src={mediaUrl(m, single ? 'large' : 'medium')} alt="" view="cover" className="absolute h-full w-full" sizes={single ? '(max-width: 768px) 100vw, 768px' : '(max-width: 768px) 50vw, 384px'} />
                </View>
            ))}
        </View>
    );
}

/** A small label such as "Pinned" or "Locked". */
export function RsBadge({ children }: { children: React.ReactNode }) {
    return <Text className="rounded-full bg-muted px-2 py-0.5 text-xs text-muted-foreground">{children}</Text>;
}

/**
 * Rich text from una-rs (`*_html`, sanitized by the server). NEO's usual
 * preprocessing decodes entities, which would turn text someone typed as
 * `<b>` back into markup, so it is skipped; the client still sanitizes.
 */
export function RsHtml({ html }: { html: string }) {
    return <Html data={html} preprocess={false} />;
}

/** When an event is, in its own time zone, as the viewer's language writes dates. */
export function eventWhen(
    event: { starts_at: string; ends_at?: string | null; all_day: boolean; timezone: string },
    locale: string,
): { day: string; month: string; full: string } {
    const zone = (() => {
        try {
            new Intl.DateTimeFormat(locale, { timeZone: event.timezone });
            return event.timezone;
        } catch {
            return undefined;
        }
    })();
    const starts = new Date(event.starts_at);
    const ends = event.ends_at ? new Date(event.ends_at) : null;
    const part = (options: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat(locale, { timeZone: zone, ...options });
    const date = part({ weekday: 'short', day: 'numeric', month: 'short', year: 'numeric' });
    const time = part({ hour: 'numeric', minute: '2-digit' });
    const sameDay = !!ends && date.format(starts) === date.format(ends);
    let full: string;
    if (event.all_day) full = ends && !sameDay ? `${date.format(starts)} – ${date.format(ends)}` : date.format(starts);
    else if (!ends) full = `${date.format(starts)}, ${time.format(starts)}`;
    else if (sameDay) full = `${date.format(starts)}, ${time.format(starts)} – ${time.format(ends)}`;
    else full = `${date.format(starts)}, ${time.format(starts)} – ${date.format(ends)}, ${time.format(ends)}`;
    return {
        day: part({ day: 'numeric' }).format(starts),
        month: part({ month: 'short' }).format(starts),
        full: zone ? `${full} (${zone.replace(/_/g, ' ')})` : full,
    };
}
