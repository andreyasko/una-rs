/**
 * Pictures in una-rs forms: a field that uploads images and holds their ids
 * (a post's cover, its attachments), and a profile's avatar and cover, which
 * una-rs sets with their own requests.
 */
import { useState, type ReactNode } from 'react';
import * as DocumentPicker from 'expo-document-picker';
import { useController } from 'react-hook-form';
import { useTranslation } from 'react-i18next';
import { useQueries, useQueryClient } from '@tanstack/react-query';
import { NeoButton } from 'app/design/controls';
import { Text } from 'app/design/typography';
import { Row, View } from 'app/design/view';
import { Icon } from 'app/ui/atoms/icon';
import Image from 'app/ui/atoms/image';
import { pickLibraryMedia } from 'app/lib/media/pick-media';
import { playCue } from 'app/lib/sound';
import { getPath, imageUrl, rs, type Schema } from 'app/lib/una-rs/client';
import { UPLOAD_MESSAGES, uploadAsset, type PickedFile } from 'app/lib/una-rs/upload';
import { mediaUrl } from './common';

type Media = Schema<'Media'>;

/** What a media field takes, as una-rs's form hint says: `any` is a file of any supported kind. */
export type Accept = 'image' | 'video' | 'image,video' | 'any';

/** Opens the document picker for files of any kind; `null` when cancelled. */
async function pickDocuments(multiple: boolean): Promise<{ assets: PickedFile[]; unsupported: number } | null> {
    try {
        const result = await DocumentPicker.getDocumentAsync({ type: '*/*', multiple, copyToCacheDirectory: true });
        if (result.canceled || !result.assets?.length) return null;
        return { assets: result.assets, unsupported: 0 };
    } catch (err) {
        console.warn('[una-rs] document pick failed:', err);
        return null;
    }
}

/** Picks images, videos or any files and uploads them one by one; reports the stored ones together, and the first problem. */
export function usePickAndUpload(multiple: boolean, accept: Accept = 'image') {
    const { t } = useTranslation();
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState('');
    // Picks shown from the device until una-rs has made its resized copies.
    const [local, setLocal] = useState<Record<string, string>>({});
    const [kinds, setKinds] = useState<Record<string, Media['kind']>>({});
    const [names, setNames] = useState<Record<string, string>>({});
    const pick = async (onStored: (media: Media[]) => void) => {
        setError('');
        const picked: { assets: PickedFile[]; unsupported: number } | null =
            accept === 'any'
                ? await pickDocuments(multiple)
                : // una-rs reads JPEG, PNG, GIF and WebP, not HEIC: iOS sends JPEG copies.
                  await pickLibraryMedia(accept === 'image' ? ['images'] : accept === 'video' ? ['videos'] : ['images', 'videos'], multiple, true);
        if (!picked) return;
        await upload(picked, onStored);
    };
    /** Uploads files picked elsewhere (a feed trigger's media button), as `pick` does. */
    const upload = async (picked: { assets: PickedFile[]; unsupported: number }, onStored: (media: Media[]) => void) => {
        setError('');
        if (picked.unsupported) setError(t(UPLOAD_MESSAGES.unsupported_type!));
        setBusy(true);
        const stored: Media[] = [];
        for (const asset of picked.assets) {
            const result = await uploadAsset(asset);
            if ('code' in result) {
                playCue('error');
                setError(t(UPLOAD_MESSAGES[result.code] ?? UPLOAD_MESSAGES.upload_failed!));
                break;
            }
            stored.push(result.media);
            setKinds((prev) => ({ ...prev, [result.media.id]: result.media.kind }));
            setNames((prev) => ({ ...prev, [result.media.id]: result.media.original_name }));
            if (result.media.kind === 'image') setLocal((prev) => ({ ...prev, [result.media.id]: asset.uri }));
        }
        setBusy(false);
        if (stored.length) onStored(stored);
    };
    return { pick, upload, busy, error, local, kinds, names };
}

/** The display URL of a stored upload: a resized copy or a video's poster, else the device's picture. */
function previewOf(media: Media | undefined, local: string | undefined) {
    if (media?.kind === 'video') {
        const poster = media.variants?.poster?.url;
        return poster ? mediaUrl({ ...media, variants: { thumb: media.variants.poster! } }, 'thumb') : '';
    }
    const url = media ? mediaUrl(media, 'thumb') : '';
    return media && Object.keys(media.variants ?? {}).length ? url : (local ?? url);
}

/** The button that adds to a media field, by what it takes. */
function addLabel(accept: Accept, multiple: boolean): string {
    if (accept === 'any') return multiple ? 'Add files' : 'Choose a file';
    if (accept === 'video') return 'Choose a video';
    if (accept === 'image') return multiple ? 'Add images' : 'Choose an image';
    return multiple ? 'Add images or videos' : 'Choose an image or a video';
}

type Picks = ReturnType<typeof usePickAndUpload>;

/** Tiles of uploads, each with a remove button; `children` go after them (an add button). */
export function MediaTiles({ ids, picks, onRemove, children }: { ids: string[]; picks: Picks; onRemove: (id: string) => void; children?: ReactNode }) {
    const { t } = useTranslation();
    const { local, kinds, names } = picks;
    // Uploads already on the item (an edit) are looked up for their pictures.
    const looked = useQueries({
        queries: ids.map((id) => ({
            queryKey: ['una-rs', 'media', id],
            queryFn: ({ signal }: { signal?: AbortSignal }) => getPath<Media>(`/api/v1/media/${id}`, signal),
            staleTime: 5 * 60_000,
            enabled: !local[id] && !kinds[id],
        })),
    });
    if (!ids.length && !children) return null;
    return (
        <Row className="flex-wrap gap-2">
            {ids.map((id, i) => {
                const media = looked[i]?.data;
                const kind = media?.kind ?? kinds[id];
                const video = kind === 'video';
                const document = kind === 'file' || kind === 'audio';
                const src = document ? '' : previewOf(media, local[id]);
                return (
                    <View key={id} className="h-24 w-24 items-center justify-center overflow-hidden rounded-xl bg-muted">
                        {!!src && !(video && !media?.variants?.poster) && <Image src={src} alt="" view="cover" className="absolute h-full w-full" sizes="96px" />}
                        {video && <Icon icon="Play" size={22} className="text-muted-foreground" />}
                        {document && (
                            <View className="items-center gap-1 px-2">
                                <Icon icon={kind === 'audio' ? 'Music' : 'FileText'} size={22} className="text-muted-foreground" />
                                <Text numberOfLines={2} className="text-center text-xs text-muted-foreground">{media?.original_name ?? names[id] ?? ''}</Text>
                            </View>
                        )}
                        <View className="absolute right-1 top-1">
                            <NeoButton
                                style="glass"
                                controlSize="mini"
                                borderShape="circle"
                                image={<Icon icon="X" size={14} />}
                                accessibilityLabel={t('Remove')}
                                onPress={() => onRemove(id)}
                            />
                        </View>
                    </View>
                );
            })}
            {children}
        </Row>
    );
}

/**
 * A form field holding upload ids: one (`cover_media_id`, a video's
 * `media_id`) or a list (`media_ids`). `accept` is the form hint's; without
 * one, a single field takes an image and a list images and videos.
 */
export function RsMediaField({ name, caption, multiple, accept }: { name: string; caption: string; multiple: boolean; accept?: Accept }) {
    const { t } = useTranslation();
    const { field, fieldState } = useController({ name });
    const ids: string[] = multiple ? ((field.value as string[] | undefined) ?? []) : field.value ? [String(field.value)] : [];
    const takes: Accept = accept ?? (multiple ? 'image,video' : 'image');
    const picks = usePickAndUpload(multiple, takes);
    const remove = (id: string) => field.onChange(multiple ? ids.filter((i) => i !== id) : '');
    const add = (media: Media[]) => {
        if (multiple) field.onChange([...ids, ...media.map((m) => m.id)]);
        else if (media[0]) field.onChange(media[0].id);
    };
    const message = picks.error || (fieldState.error?.message ?? '');
    return (
        <View className="gap-2">
            <Text className="font-semibold text-sm text-card-foreground">{caption}</Text>
            <MediaTiles ids={ids} picks={picks} onRemove={remove}>
                {(multiple || ids.length === 0) && (
                    <NeoButton
                        style="bordered"
                        image={<Icon icon={takes === 'any' ? 'FilePlus' : takes === 'video' ? 'Video' : 'ImagePlus'} size={18} />}
                        label={t(addLabel(takes, multiple))}
                        loading={picks.busy}
                        disabled={picks.busy}
                        onPress={() => void picks.pick(add)}
                    />
                )}
            </MediaTiles>
            {!!message && <Text accessibilityRole="alert" className="text-sm text-destructive-text">{message}</Text>}
        </View>
    );
}

/** A profile's avatar and cover, each replaced or removed at once (not with the form's Save). */
export function ProfileImages({ profileId }: { profileId: string }) {
    const { t } = useTranslation();
    const qc = useQueryClient();
    const [profile, setProfile] = useState<Schema<'Profile'> | null>(null);
    const [loaded] = useQueries({
        queries: [{
            queryKey: ['una-rs', 'profile', profileId],
            queryFn: ({ signal }: { signal?: AbortSignal }) => getPath<Schema<'Profile'>>(`/api/v1/profiles/${profileId}`, signal),
        }],
    });
    const current = profile ?? loaded?.data ?? null;
    const avatar = usePickAndUpload(false);
    const cover = usePickAndUpload(false);
    const [error, setError] = useState('');

    const set = async (which: 'avatar' | 'cover', media: Media | null) => {
        setError('');
        const path = { params: { path: { id: profileId } } };
        const result = media
            ? which === 'avatar'
                ? await rs().PUT('/api/v1/profiles/{id}/avatar', { ...path, body: { media_id: media.id } })
                : await rs().PUT('/api/v1/profiles/{id}/cover', { ...path, body: { media_id: media.id } })
            : which === 'avatar'
              ? await rs().DELETE('/api/v1/profiles/{id}/avatar', path)
              : await rs().DELETE('/api/v1/profiles/{id}/cover', path);
        if (result.error || !result.data) {
            playCue('error');
            setError(t('Something went wrong. Try again.'));
            return;
        }
        playCue('success', { emphasis: 'subtle' });
        setProfile(result.data);
        qc.setQueryData(['una-rs', 'profile', profileId], result.data);
    };

    const picture = (which: 'avatar' | 'cover') => {
        const path = current?.[which];
        const upload = which === 'avatar' ? avatar : cover;
        return (
            <View className="gap-2">
                <Text className="font-semibold text-sm text-card-foreground">{which === 'avatar' ? t('Avatar') : t('Cover')}</Text>
                <Row className="items-center gap-3">
                    <View className={`${which === 'avatar' ? 'h-20 w-20 rounded-full' : 'h-20 w-40 rounded-xl'} overflow-hidden bg-muted`}>
                        {!!path && <Image src={imageUrl(path, which === 'avatar' ? 'thumb' : 'medium')} alt="" view="cover" className="absolute h-full w-full" sizes="160px" />}
                    </View>
                    <NeoButton
                        style="bordered"
                        controlSize="small"
                        label={path ? t('Replace') : t('Choose an image')}
                        loading={upload.busy}
                        disabled={upload.busy}
                        onPress={() => void upload.pick((media) => void set(which, media[0] ?? null))}
                    />
                    {!!path && <NeoButton style="borderless" controlSize="small" role="destructive" label={t('Remove')} onPress={() => void set(which, null)} />}
                </Row>
                {!!upload.error && <Text accessibilityRole="alert" className="text-sm text-destructive-text">{upload.error}</Text>}
            </View>
        );
    };

    return (
        <View className="gap-4">
            {picture('avatar')}
            {picture('cover')}
            {!!error && <Text accessibilityRole="alert" className="text-sm text-destructive-text">{error}</Text>}
        </View>
    );
}
