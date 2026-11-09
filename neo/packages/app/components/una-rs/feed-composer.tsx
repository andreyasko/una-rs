/** The feed's post form, loaded when its trigger opens it (`feed-trigger.tsx`). */
import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { Input, InputMulti, NeoButton } from 'app/design/controls';
import { Text } from 'app/design/typography';
import { Row, View } from 'app/design/view';
import { Icon } from 'app/ui/atoms/icon';
import { rs, type Schema } from 'app/lib/una-rs/client';
import { refreshLists, textToHtml } from 'app/lib/una-rs/actions';
import { send as sendWrite } from 'app/lib/una-rs/pending';
import type { PickedFile } from 'app/lib/una-rs/upload';
import { RsLinks } from './attachments';
import { MediaTiles, usePickAndUpload } from './media';
import { useRefusal, WaitingWrites } from './actions';

/**
 * The post form a feed's trigger opens (`feed-trigger.tsx`): text, pictures and
 * videos, a poll, link previews. With `contextId` it posts into that group.
 * `picked` are files chosen before it opened (the trigger's media button), which
 * it uploads first.
 */
export default function FeedComposer({ contextId, picked, edit, onPosted }: {
    contextId?: string;
    picked?: { assets: PickedFile[]; unsupported: number } | null;
    /** A feed post to change: its words only, as UNA's edit form. */
    edit?: { id: string; text: string };
    onPosted?: () => void;
}) {
    const { t } = useTranslation();
    const qc = useQueryClient();
    const refusal = useRefusal();
    const [text, setText] = useState(edit?.text ?? '');
    const [poll, setPoll] = useState<PollDraft | null>(null);
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState<string | null>(null);
    const [dismissed, setDismissed] = useState<string[]>([]);
    const [media, setMedia] = useState<string[]>([]);
    const picks = usePickAndUpload(true, 'image,video');
    const addMedia = (stored: Schema<'Media'>[]) => setMedia((prev) => [...prev, ...stored.map((m) => m.id)]);
    // Files picked from the trigger, uploaded once when the form opens.
    useEffect(() => {
        if (picked) void picks.upload(picked, addMedia);
        // eslint-disable-next-line react-hooks/exhaustive-deps -- once, for the files it opened with
    }, []);
    const preview = useLinkPreview(text, dismissed);
    const options = poll?.options.map((o) => o.trim()).filter(Boolean) ?? [];
    const ready = !picks.busy && (poll ? !!poll.question.trim() && options.length >= 2 : !!text.trim() || media.length > 0);

    const save = async () => {
        if (!edit || !text.trim() || busy) return;
        setBusy(true);
        setError(null);
        const r = await rs().PATCH('/api/v1/feed-posts/{id}', { params: { path: { id: edit.id } }, body: { body_html: textToHtml(text) } });
        setBusy(false);
        if (r.error) {
            setError(refusal(r.error));
            return;
        }
        await refreshLists(qc, (e) => e.includes('/feeds/') || e.includes('/timeline'));
        onPosted?.();
    };

    const send = async () => {
        if (edit) return save();
        if (!ready || busy) return;
        setBusy(true);
        setError(null);
        const closed = dismissed;
        const sent = await sendWrite<Schema<'Activity'>>({
            method: 'POST',
            path: '/api/v1/feed-posts',
            body: {
                body_html: text.trim() ? textToHtml(text) : '',
                ...(contextId ? { context_id: contextId } : {}),
                ...(media.length ? { media_ids: media } : {}),
                ...(poll ? { poll: { question: poll.question.trim(), options, hidden_results: poll.hidden } } : {}),
            },
            kind: 'post',
            label: poll?.question.trim() || text.trim(),
            target: contextId ?? 'feed',
        });
        if (sent.status === 'refused') {
            setBusy(false);
            setError(refusal(sent.error));
            return;
        }
        // A preview the author closed stays off the post.
        const posted = async (activity: Schema<'Activity'> | undefined) => {
            const item = activity?.object;
            if (!item) return;
            await Promise.all(
                item.links
                    .filter((l) => closed.includes(l.url))
                    .map((l) => rs().DELETE('/api/v1/content/{id}/links/{link_id}', { params: { path: { id: item.id, link_id: l.id } } })),
            );
            await refreshLists(qc, (e) => e.includes('/feeds/') || e.includes('/timeline'));
        };
        if (sent.status === 'sent') await posted(sent.data);
        // Offline: it waits under the box and goes out when the connection is back.
        else if (sent.status === 'queued') void sent.settled.then((r) => {
            if (r.status === 'sent') void posted(r.data);
        });
        setBusy(false);
        setText('');
        setPoll(null);
        setDismissed([]);
        setMedia([]);
        onPosted?.();
    };

    return (
        <View className="gap-2">
            <InputMulti
                autoFocus={!picked}
                value={text}
                onChangeText={setText}
                placeholder={poll ? t('Say something about your poll (optional)') : t("What's on your mind?")}
                accessibilityLabel={t("What's on your mind?")}
                style={{ minHeight: 22 * 2 + 18 }}
            />
            {preview && (
                <View>
                    <RsLinks links={[preview]} />
                    <View className="absolute right-2 top-2">
                        <NeoButton
                            style="glass"
                            controlSize="mini"
                            borderShape="circle"
                            image={<Icon icon="X" size={14} />}
                            accessibilityLabel={t('Remove preview')}
                            onPress={() => setDismissed([...dismissed, preview.url])}
                        />
                    </View>
                </View>
            )}
            <MediaTiles ids={media} picks={picks} onRemove={(id) => setMedia(media.filter((m) => m !== id))} />
            <WaitingWrites kind="post" target={contextId ?? 'feed'} />
            {poll && <PollDraftEditor value={poll} onChange={setPoll} />}
            <Row className="items-center justify-end gap-3">
                {!!(error || picks.error) && <Text role="alert" className="flex-1 text-sm text-destructive-text">{error || picks.error}</Text>}
                {!edit && (
                    <NeoButton
                        style="borderless"
                        controlSize="small"
                        image={<Icon icon="ImagePlus" size={16} />}
                        label={t('Photo or video')}
                        loading={picks.busy}
                        disabled={picks.busy}
                        onPress={() => void picks.pick(addMedia)}
                    />
                )}
                {!poll && !edit && (
                    <NeoButton
                        style="borderless"
                        controlSize="small"
                        image={<Icon icon="ChartBar" size={16} />}
                        label={t('Poll')}
                        onPress={() => setPoll({ question: '', options: ['', ''], hidden: false })}
                    />
                )}
                <NeoButton
                    style="borderedProminent"
                    controlSize="small"
                    label={edit ? t('Save') : t('Post')}
                    loading={busy}
                    disabled={edit ? !text.trim() : !ready}
                    onPress={() => void send()}
                />
            </Row>
        </View>
    );
}

type PollDraft = { question: string; options: string[]; hidden: boolean };

/** A poll being written in the feed composer: a question and 2 to 10 answers. */
function PollDraftEditor({ value, onChange }: { value: PollDraft; onChange: (poll: PollDraft | null) => void }) {
    const { t } = useTranslation();
    const setOption = (i: number, title: string) => onChange({ ...value, options: value.options.map((o, j) => (j === i ? title : o)) });
    return (
        <View className="gap-2 rounded-xl bg-muted/50 p-3">
            <Row className="items-center justify-between">
                <Text className="text-sm font-semibold text-card-foreground">{t('Poll')}</Text>
                <NeoButton style="borderless" controlSize="small" role="destructive" label={t('Remove poll')} onPress={() => onChange(null)} />
            </Row>
            <Input value={value.question} onChangeText={(question: string) => onChange({ ...value, question })} placeholder={t('Question')} accessibilityLabel={t('Question')} maxLength={300} />
            {value.options.map((option, i) => (
                <Row key={i} className="items-center gap-2">
                    <View className="flex-1">
                        <Input
                            value={option}
                            onChangeText={(title: string) => setOption(i, title)}
                            placeholder={t('Answer {{n}}', { n: i + 1 })}
                            accessibilityLabel={t('Answer {{n}}', { n: i + 1 })}
                            maxLength={200}
                        />
                    </View>
                    {value.options.length > 2 && (
                        <NeoButton
                            style="borderless"
                            controlSize="small"
                            image="X"
                            accessibilityLabel={t('Remove answer')}
                            onPress={() => onChange({ ...value, options: value.options.filter((_, j) => j !== i) })}
                        />
                    )}
                </Row>
            ))}
            <Row className="items-center justify-between">
                {value.options.length < 10 ? (
                    <NeoButton style="borderless" controlSize="small" image="Plus" label={t('Add answer')} onPress={() => onChange({ ...value, options: [...value.options, ''] })} />
                ) : (
                    <View />
                )}
                <NeoButton
                    style={value.hidden ? 'bordered' : 'borderless'}
                    controlSize="small"
                    image={value.hidden ? 'EyeOff' : 'Eye'}
                    label={value.hidden ? t('Results after voting') : t('Results for everyone')}
                    onPress={() => onChange({ ...value, hidden: !value.hidden })}
                />
            </Row>
        </View>
    );
}

/** The first web address in `text`, without punctuation after it. */
function firstUrl(text: string): string | null {
    const match = /https?:\/\/[^\s<>"']+/i.exec(text);
    return match ? match[0].replace(/[.,;:!?)\]]+$/, '') : null;
}

/**
 * A preview of the first link in a draft, fetched once typing pauses; none
 * for links the author closed or pages that gave nothing to show.
 */
function useLinkPreview(text: string, dismissed: string[]): Schema<'LinkPreview'> | null {
    const [url, setUrl] = useState<string | null>(null);
    const found = firstUrl(text);
    useEffect(() => {
        const timer = setTimeout(() => setUrl(found), 700);
        return () => clearTimeout(timer);
    }, [found]);
    const { data } = useQuery({
        queryKey: ['una-rs', 'link-preview', url],
        queryFn: async () => (await rs().POST('/api/v1/link-previews', { body: { url: url! } })).data ?? null,
        enabled: !!url,
        staleTime: 10 * 60_000,
        retry: false,
    });
    if (!found || !data || data.state !== 'ready') return null;
    // The server's form of the address: compare both.
    if (dismissed.includes(data.url) || dismissed.includes(found)) return null;
    return data;
}

