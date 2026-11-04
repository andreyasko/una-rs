/**
 * Photos, videos, files and albums from una-rs: their cards in lists and
 * their own pages. One `FileItem` shape covers the first three, by `kind`.
 */
import { useState } from 'react';
import { Linking } from 'react-native';
import { useTranslation } from 'react-i18next';
import { useQueryClient } from '@tanstack/react-query';
import { NeoButton, NeoButtonLink } from 'app/design/controls';
import { H1, Text } from 'app/design/typography';
import { Row, View } from 'app/design/view';
import { UnitTitle, UnitWrapper } from 'app/components/units/helpers';
import { Icon } from 'app/ui/atoms/icon';
import Image from 'app/ui/atoms/image';
import Link from 'app/ui/atoms/link';
import { useRouter } from 'app/lib/hooks/router';
import { playCue } from 'app/lib/sound';
import { removeCached } from 'app/lib/una-rs/actions';
import { paths, rs, type BlockData, type Schema } from 'app/lib/una-rs/client';
import { ItemActions } from './actions';
import { RsLinks, RsVideos } from './attachments';
import { RsAuthor, RsBadge, RsHtml, mediaUrl, useCount } from './common';

type FileItem = Schema<'FileItem'>;
type Album = Schema<'Album'>;
type Media = Schema<'Media'>;

/** "2.4 MB". */
export function formatSize(bytes: number): string {
    if (bytes < 1024) return `${bytes} B`;
    const units = ['KB', 'MB', 'GB'];
    let value = bytes / 1024;
    let unit = 0;
    while (value >= 1024 && unit < units.length - 1) {
        value /= 1024;
        unit += 1;
    }
    return `${value < 10 ? value.toFixed(1) : Math.round(value)} ${units[unit]}`;
}

/** "1:05" for a video's length. */
function formatDuration(ms: number | null | undefined): string {
    if (!ms) return '';
    const seconds = Math.round(ms / 1000);
    return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`;
}

/** A still for a photo or a video: a resized copy, or the video's poster. */
function stillOf(media: Media | null | undefined, size: 'thumb' | 'medium' | 'large' = 'medium'): string {
    if (!media) return '';
    if (media.kind === 'video') {
        const poster = media.variants?.poster;
        return poster ? mediaUrl({ ...media, variants: { [size]: poster } }, size) : '';
    }
    return media.kind === 'image' ? mediaUrl(media, size) : '';
}

/** A signed una-rs file URL as this platform loads it. */
function fileUrl(url: string): string {
    return mediaUrl({ url, variants: {} } as unknown as Media);
}

function FileIcon({ media, size = 22 }: { media: Media | null | undefined; size?: number }) {
    const icon = media?.kind === 'audio' ? 'Music' : media?.kind === 'video' ? 'Video' : media?.kind === 'image' ? 'Image' : 'FileText';
    return <Icon icon={icon} size={size} className="text-muted-foreground" />;
}

/** One photo, video or file in a list: a tile for pictures, a row for files. */
export function FileItemCard({ item, index = 0 }: { item: FileItem; index?: number }) {
    const { t } = useTranslation();
    const count = useCount();
    const url = paths.item(item.kind, item.id);
    if (item.kind === 'file') {
        const media = item.media;
        return (
            <UnitWrapper data={{ id: item.id, url }} module="bx_files" as="list" padding="p-3 gap-3" className="">
                <Row className="flex-1 min-w-0 items-center gap-3">
                    <View className="h-12 w-12 items-center justify-center overflow-hidden rounded-lg bg-muted">
                        {media?.kind === 'image' ? (
                            <Image src={stillOf(media, 'thumb')} alt="" view="cover" className="absolute h-full w-full" sizes="48px" />
                        ) : (
                            <FileIcon media={media} />
                        )}
                    </View>
                    <View className="flex-1 min-w-0 gap-1">
                        <UnitTitle title={item.title} skeleton={false} />
                        <Text numberOfLines={1} className="text-xs text-muted-foreground">
                            {[media?.original_name, media ? formatSize(media.size) : ''].filter(Boolean).join(' · ')}
                        </Text>
                    </View>
                    <View className="shrink-0">
                        <RsAuthor profile={item.author} at={item.published_at ?? item.created_at} />
                    </View>
                </Row>
            </UnitWrapper>
        );
    }
    const still = stillOf(item.media);
    const video = item.kind === 'video';
    return (
        <UnitWrapper data={{ id: item.id, url }} module={video ? 'bx_videos' : 'bx_photos'} padding="p-2 gap-2" className="">
            <View className={`${video ? 'aspect-video' : 'aspect-square'} w-full items-center justify-center overflow-hidden rounded-lg bg-muted`}>
                {!!still && <Image src={still} alt={item.title} view="cover" className="absolute h-full w-full" priority={index < 4} sizes="(max-width: 640px) 50vw, 320px" />}
                {video && !still && <Icon icon={item.embed_url ? 'Link' : 'Video'} size={28} className="text-muted-foreground" />}
                {video && !!still && (
                    <View className="h-10 w-10 items-center justify-center rounded-full bg-black/50">
                        <Icon icon="Play" size={18} className="text-white" />
                    </View>
                )}
                {video && !!item.media?.duration_ms && (
                    <View className="absolute bottom-1.5 right-1.5 rounded bg-black/60 px-1.5 py-0.5">
                        <Text className="text-xs text-white tabular-nums">{formatDuration(item.media.duration_ms)}</Text>
                    </View>
                )}
            </View>
            <View className="gap-1 px-1 pb-1">
                <UnitTitle title={item.title} skeleton={false} />
                <Row className="items-center gap-2">
                    {item.state === 'processing' && <RsBadge>{t('Processing')}</RsBadge>}
                    {item.stats.comments > 0 && (
                        <Text className="text-xs text-muted-foreground">{count(item.stats.comments, '{{count}} comment', '{{count}} comments')}</Text>
                    )}
                </Row>
            </View>
        </UnitWrapper>
    );
}

/** An album in a list: its first picture, title and size. */
export function AlbumCard({ item: album, index = 0 }: { item: Album; index?: number }) {
    const count = useCount();
    const cover = album.preview[0];
    const still = stillOf(cover);
    return (
        <UnitWrapper data={{ id: album.id, url: paths.album(album.id) }} module="bx_albums" padding="p-2 gap-2" className="">
            <View className="aspect-[4/3] w-full items-center justify-center overflow-hidden rounded-lg bg-muted">
                {still ? (
                    <Image src={still} alt={album.title} view="cover" className="absolute h-full w-full" priority={index < 4} sizes="(max-width: 640px) 100vw, 400px" />
                ) : (
                    <Icon icon="Images" size={28} className="text-muted-foreground" />
                )}
            </View>
            <View className="gap-1 px-1 pb-1">
                <UnitTitle title={album.title} skeleton={false} />
                <Text className="text-xs text-muted-foreground">{count(album.stats.items, '{{count}} item', '{{count}} items')}</Text>
                <RsAuthor profile={album.author} at={album.published_at ?? album.created_at} />
            </View>
        </UnitWrapper>
    );
}

/** Deletes an item the viewer may delete, then leaves its page. */
function DeleteButton({ path, id, after }: { path: '/api/v1/photos/{id}' | '/api/v1/videos/{id}' | '/api/v1/files/{id}' | '/api/v1/albums/{id}'; id: string; after: string }) {
    const { t } = useTranslation();
    const qc = useQueryClient();
    const router = useRouter();
    const [busy, setBusy] = useState(false);
    const remove = async () => {
        setBusy(true);
        const { error } = await rs().DELETE(path, { params: { path: { id } } });
        setBusy(false);
        if (error) {
            playCue('error');
            return;
        }
        playCue('success', { emphasis: 'subtle' });
        removeCached(qc, id);
        router.replace(after);
    };
    return (
        <NeoButton
            style="borderless"
            controlSize="small"
            role="destructive"
            loading={busy}
            image={<Icon icon="Trash2" size={16} />}
            accessibilityLabel={t('Delete')}
            onPress={() => void remove()}
        />
    );
}

/** A file's card on its page: what it is and a download. */
function Download({ media }: { media: Media }) {
    const { t } = useTranslation();
    return (
        <Row className="items-center gap-3 rounded-xl bg-muted/50 p-3">
            <View className="h-12 w-12 items-center justify-center rounded-lg bg-muted">
                <FileIcon media={media} size={24} />
            </View>
            <View className="flex-1 min-w-0">
                <Text numberOfLines={1} className="text-sm font-semibold text-foreground">{media.original_name || t('File')}</Text>
                <Text className="text-xs text-muted-foreground">{[media.mime, formatSize(media.size)].join(' · ')}</Text>
            </View>
            <NeoButton
                style="borderedProminent"
                controlSize="small"
                image={<Icon icon="Download" size={16} />}
                label={t('Download')}
                onPress={() => void Linking.openURL(fileUrl(media.download_url))}
            />
        </Row>
    );
}

/** A photo, video or file on its own page. */
export function FileItemView({ data: item }: { data: BlockData['photos.view'] }) {
    const { t } = useTranslation();
    const media = item.media;
    const page = paths.item(item.kind, item.id);
    const list = item.kind === 'photo' ? '/photos' : item.kind === 'video' ? '/videos' : '/files';
    const aspect = media?.width && media?.height ? media.width / media.height : 4 / 3;
    // A video link's preview is the video; the rest are links in the text.
    const links = item.embed_url ? item.links.filter((l) => l.url !== item.embed_url) : item.links;
    const embedded = item.embed_url ? item.links.filter((l) => l.url === item.embed_url) : [];
    return (
        <View className="gap-4">
            {item.kind === 'photo' && media && (
                <View className="w-full overflow-hidden rounded-2xl bg-muted" style={{ aspectRatio: Math.min(Math.max(aspect, 0.5), 2.5) }}>
                    <Image src={stillOf(media, 'large')} alt={item.title} view="cover" contentFit="contain" className="absolute h-full w-full" priority sizes="(max-width: 768px) 100vw, 960px" />
                </View>
            )}
            {item.kind === 'video' && media && <RsVideos media={[media]} />}
            {item.kind === 'video' && item.embed_url && (
                embedded.length ? (
                    <RsLinks links={embedded} />
                ) : (
                    <NeoButton style="bordered" image={<Icon icon="ExternalLink" size={16} />} label={t('Watch the video')} onPress={() => void Linking.openURL(item.embed_url!)} />
                )
            )}
            {item.kind === 'file' && media?.kind === 'image' && (
                <View className="w-full overflow-hidden rounded-2xl bg-muted" style={{ aspectRatio: Math.min(Math.max(aspect, 0.5), 2.5) }}>
                    <Image src={stillOf(media, 'large')} alt="" view="cover" contentFit="contain" className="absolute h-full w-full" sizes="(max-width: 768px) 100vw, 960px" />
                </View>
            )}
            {item.kind === 'file' && media?.kind === 'video' && <RsVideos media={[media]} />}
            <H1>{item.title}</H1>
            <Row className="items-center gap-3">
                <View className="flex-1 min-w-0">
                    <RsAuthor profile={item.author} at={item.published_at ?? item.created_at} size="sm" />
                </View>
                {item.state === 'hidden' && <RsBadge>{t('Hidden')}</RsBadge>}
                {item.moderation === 'pending' && <RsBadge>{t('Awaiting review')}</RsBadge>}
            </Row>
            {item.kind === 'file' && media && <Download media={media} />}
            {!!item.text_html && <RsHtml html={item.text_html} />}
            <RsLinks links={links} />
            {item.album_id && (
                <Link href={paths.album(item.album_id)}>
                    <Row className="items-center gap-1">
                        <Icon icon="Images" size={14} className="text-accent-foreground" />
                        <Text className="text-sm text-accent-foreground">{t('In an album')}</Text>
                    </Row>
                </Link>
            )}
            <Row className="items-center gap-1">
                <View className="flex-1 min-w-0">
                    <ItemActions id={item.id} viewer={item.viewer} stats={item.stats} edit={paths.edit(page)} />
                </View>
                {item.viewer?.can_delete && (
                    <DeleteButton
                        path={item.kind === 'photo' ? '/api/v1/photos/{id}' : item.kind === 'video' ? '/api/v1/videos/{id}' : '/api/v1/files/{id}'}
                        id={item.id}
                        after={item.album_id ? paths.album(item.album_id) : list}
                    />
                )}
            </Row>
        </View>
    );
}

/** An album's page head: title, description and what the viewer may do. */
export function AlbumView({ data: album }: { data: BlockData['albums.view'] }) {
    const { t } = useTranslation();
    const count = useCount();
    return (
        <View className="gap-4">
            <H1>{album.title}</H1>
            <Row className="items-center gap-3">
                <View className="flex-1 min-w-0">
                    <RsAuthor profile={album.author} at={album.published_at ?? album.created_at} size="sm" />
                </View>
                <Text className="shrink-0 text-xs text-muted-foreground">{count(album.stats.items, '{{count}} item', '{{count}} items')}</Text>
            </Row>
            {!!album.text_html && <RsHtml html={album.text_html} />}
            <RsLinks links={album.links} />
            <Row className="items-center gap-1">
                <View className="flex-1 min-w-0">
                    <ItemActions id={album.id} viewer={album.viewer} stats={album.stats} edit={paths.edit(paths.album(album.id))} />
                </View>
                {album.viewer?.can_edit && (
                    <NeoButtonLink href={`${paths.album(album.id)}/add`} style="bordered" controlSize="small" image={<Icon icon="ImagePlus" size={16} />} label={t('Add')} />
                )}
                {album.viewer?.can_delete && <DeleteButton path="/api/v1/albums/{id}" id={album.id} after="/albums" />}
            </Row>
        </View>
    );
}

/** Files attached to a feed item, as download rows. */
export function RsFiles({ media }: { media: Media[] | null | undefined }) {
    const files = (media ?? []).filter((m) => m.kind === 'file' || m.kind === 'audio');
    if (!files.length) return null;
    return (
        <View className="gap-2">
            {files.map((m) => (
                <Download key={m.id} media={m} />
            ))}
        </View>
    );
}
