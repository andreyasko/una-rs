/**
 * What items carry besides text and pictures: a poll, previews of the links
 * in their text and videos. una-rs sends all three with every post, feed
 * item and discussion.
 */
import { useState } from 'react';
import { Linking, Pressable } from 'react-native';
import { useFormContext, useWatch } from 'react-hook-form';
import { useTranslation } from 'react-i18next';
import { useQueryClient } from '@tanstack/react-query';
import { NeoButton } from 'app/design/controls';
import { Text } from 'app/design/typography';
import { Row, View } from 'app/design/view';
import { components } from 'app/components/registry';
import { getColor } from 'app/components/elements/chart';
import Image from 'app/ui/atoms/image';
import RadioButton from 'app/ui/atoms/radiobutton';
import Video from 'app/ui/atoms/video';
import { appSetting } from 'app/lib/util';
import { playCue } from 'app/lib/sound';
import { imageUrl, type Schema } from 'app/lib/una-rs/client';
import { patchCached } from 'app/lib/una-rs/actions';
import { send as sendWrite } from 'app/lib/una-rs/pending';
import { mediaUrl, useCount } from './common';

type Poll = Schema<'Poll'>;
type LinkPreview = Schema<'LinkPreview'>;
type Media = Schema<'Media'>;

/** A poll: answers to vote for, then how the votes went once it shows them. */
export function RsPoll({ poll: initial }: { poll: Poll }) {
    const { t } = useTranslation();
    const count = useCount();
    const qc = useQueryClient();
    const [poll, setPoll] = useState(initial);
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState('');
    const [waiting, setWaiting] = useState(false);
    const voted = poll.viewer?.voted ?? null;
    const colors = (appSetting('theme', 'profile_colors') as string[]).map((c) => getColor(c));

    const counted = (data: Poll) => {
        setPoll(data);
        // Cards of the same item elsewhere show the vote too.
        patchCached(qc, poll.content_id, (item) => (item.poll ? { ...item, poll: data } : item.object ? { ...item, object: { ...item.object, poll: data } } : item));
    };
    const vote = async (option: string) => {
        setBusy(true);
        setError('');
        const before = poll;
        const sent = await sendWrite<Poll>({
            method: 'PUT',
            path: `/api/v1/polls/${poll.id}/vote`,
            body: { option_id: option },
            slot: 'poll:' + poll.id,
            kind: 'vote',
        });
        setBusy(false);
        const refused = () => {
            playCue('error');
            setPoll(before);
            setWaiting(false);
            setError(t('Your vote wasn\'t counted. Try again.'));
        };
        if (sent.status === 'refused') return refused();
        playCue('toggle', { group: 'reactions' });
        if (sent.status === 'sent') return counted(sent.data);
        if (sent.status !== 'queued') return;
        // Offline: the choice shows now and is counted when the connection is back.
        setWaiting(true);
        setPoll({ ...before, viewer: before.viewer ? { ...before.viewer, voted: option } : before.viewer });
        const result = await sent.settled;
        setWaiting(false);
        if (result.status === 'sent') counted(result.data);
        else if (result.status === 'refused') refused();
    };

    const showResults = poll.results_visible && (voted !== null || !poll.viewer?.can_vote);
    return (
        <View className="w-full gap-1.5 rounded-xl bg-muted/50 p-3">
            <Text className="p-1 text-base font-semibold text-foreground">{poll.question}</Text>
            {showResults
                ? poll.options.map((option, i) => {
                      const share = poll.voters > 0 ? Math.round(((option.votes ?? 0) / poll.voters) * 100) : 0;
                      return (
                          <Row key={option.id} className="mt-1 min-h-12 w-full overflow-hidden rounded-lg">
                              <View className="absolute h-full rounded-lg opacity-40" style={{ width: `${share}%`, backgroundColor: colors[i % colors.length] }} />
                              <View className="min-h-12 w-3 rounded-lg" style={{ backgroundColor: colors[i % colors.length] }} />
                              <View className="flex-1 justify-center px-2 py-1.5">
                                  <Text className="text-sm font-semibold text-foreground">
                                      {option.title}
                                      {option.id === voted ? ` · ${t('Your vote')}` : ''}
                                  </Text>
                                  <Text className="text-xs text-muted-foreground tabular-nums">
                                      {share}% ({count(option.votes ?? 0, '{{count}} vote', '{{count}} votes')})
                                  </Text>
                              </View>
                          </Row>
                      );
                  })
                : poll.options.map((option) => (
                      <Row key={option.id} className="items-center rounded-lg border border-border/60 bg-card web:hover:border-ring">
                          <RadioButton
                              value={option.id}
                              status={option.id === voted ? 'checked' : 'unchecked'}
                              title={option.title}
                              disabled={busy || !poll.viewer?.can_vote}
                              onPress={() => void vote(option.id)}
                          />
                      </Row>
                  ))}
            <Text className="px-1 text-xs text-muted-foreground">
                {count(poll.voters, '{{count}} person voted', '{{count}} people voted')}
                {!poll.results_visible ? ` · ${t('Results show after you vote')}` : ''}
                {!poll.viewer ? ` · ${t('Sign in to vote')}` : ''}
            </Text>
            {!!error && <Text accessibilityRole="alert" className="px-1 text-sm text-destructive-text">{error}</Text>}
            {waiting && <Text className="px-1 text-xs text-muted-foreground">{t('Your vote will be counted when you are back online.')}</Text>}
        </View>
    );
}

/** Cards for the web pages an item links to. */
export function RsLinks({ links }: { links: LinkPreview[] | null | undefined }) {
    if (!links?.length) return null;
    return (
        <View className="gap-2">
            {links.map((link) => (
                <Pressable
                    key={link.id}
                    accessibilityRole="link"
                    accessibilityLabel={link.title || link.url}
                    onPress={() => void Linking.openURL(link.url)}
                    className="overflow-hidden rounded-xl bg-card shadow-card-outline dark:shadow-card-outline-deep web:hover:bg-muted/40"
                >
                    {link.image && (
                        <View className="w-full bg-muted" style={{ aspectRatio: Math.max(link.image.width / Math.max(link.image.height, 1), 1.6) }}>
                            <Image src={imageUrl(link.image.path)} alt="" view="cover" className="absolute h-full w-full" sizes="(max-width: 768px) 100vw, 640px" />
                        </View>
                    )}
                    <View className="gap-0.5 p-3">
                        <Text className="text-xs uppercase text-muted-foreground" numberOfLines={1}>{link.site_name || link.host}</Text>
                        {!!link.title && <Text className="text-sm font-semibold text-foreground" numberOfLines={2}>{link.title}</Text>}
                        {!!link.description && <Text className="text-sm text-muted-foreground" numberOfLines={2}>{link.description}</Text>}
                    </View>
                </Pressable>
            ))}
        </View>
    );
}

/** An item's videos: the playable copy with its poster, once una-rs has made them. */
export function RsVideos({ media }: { media: Media[] | null | undefined }) {
    const { t } = useTranslation();
    const videos = (media ?? []).filter((m) => m.kind === 'video' && m.state !== 'failed');
    if (!videos.length) return null;
    return (
        <View className="gap-2">
            {videos.map((m) => {
                const variants = m.variants ?? {};
                const playable = mediaPath(variants.mp4?.url ?? m.url);
                const poster = variants.poster ? mediaPath(variants.poster.url) : undefined;
                return (
                    <View key={m.id} className="aspect-video w-full overflow-hidden rounded-xl bg-muted">
                        {m.state === 'processing' ? (
                            <View className="h-full w-full items-center justify-center">
                                <Text className="text-sm text-muted-foreground">{t('Preparing the video…')}</Text>
                            </View>
                        ) : (
                            <Video src={playable} poster={poster} controls fill />
                        )}
                    </View>
                );
            })}
        </View>
    );
}

/** A signed media URL as `mediaUrl` serves it (a path on web). */
function mediaPath(url: string): string {
    return mediaUrl({ url, variants: {} } as unknown as Media);
}

type PollValue = { question: string; options: string[]; hidden_results: number | boolean };

/** The empty editor value; a poll that stays empty isn't sent. */
export const EMPTY_POLL: PollValue = { question: '', options: ['', ''], hidden_results: 0 };

/** The poll as una-rs takes it, or `undefined` for none. */
export function pollBody(value: unknown): unknown {
    const poll = value as PollValue | undefined;
    if (!poll) return undefined;
    const options = (poll.options ?? []).map((o) => String(o ?? '').trim()).filter(Boolean);
    const question = String(poll.question ?? '').trim();
    if (!question && !options.length) return undefined;
    return { question, options, hidden_results: !!Number(poll.hidden_results) };
}

/** Writes a poll in a form: hidden until asked for, with 2 to 10 answers. */
export function RsPollField({ name, error }: { name: string; error?: string }) {
    const { t } = useTranslation();
    const { getValues, setValue } = useFormContext();
    // The answers' own fields write `poll.options.N`, so read the poll live.
    const value = (useWatch({ name }) as PollValue | undefined) ?? EMPTY_POLL;
    const [open, setOpen] = useState(!!pollBody(value));
    const fields = components['form-field'] as Record<string, React.ComponentType<any>>;
    const Text_ = fields.text;
    const Switcher = fields.switcher;
    if (!open) {
        return (
            <View className="items-start">
                <NeoButton style="bordered" image="ChartBar" label={t('Add a poll')} onPress={() => setOpen(true)} />
            </View>
        );
    }
    const set = (change: Partial<PollValue>) =>
        setValue(name, { ...((getValues(name) as PollValue | undefined) ?? EMPTY_POLL), ...change }, { shouldDirty: true });
    return (
        <View className="gap-3 rounded-xl bg-muted/50 p-3">
            <Row className="items-center justify-between">
                <Text className="text-sm font-semibold text-card-foreground">{t('Poll')}</Text>
                <NeoButton
                    style="borderless"
                    controlSize="small"
                    role="destructive"
                    label={t('Remove poll')}
                    onPress={() => {
                        setValue(name, EMPTY_POLL, { shouldDirty: true });
                        setOpen(false);
                    }}
                />
            </Row>
            {Text_ && <Text_ name={`${name}.question`} type="text" format="default" caption={t('Question')} value={value.question} attrs={{ maxLength: 300 }} />}
            {value.options.map((_, i) => (
                <Row key={i} className="items-end gap-2">
                    <View className="flex-1">
                        {Text_ && <Text_ name={`${name}.options.${i}`} type="text" format="default" caption={t('Answer {{n}}', { n: i + 1 })} value={value.options[i]} attrs={{ maxLength: 200 }} />}
                    </View>
                    {value.options.length > 2 && (
                        <NeoButton
                            style="borderless"
                            controlSize="small"
                            image="X"
                            accessibilityLabel={t('Remove answer')}
                            onPress={() => set({ options: ((getValues(name) as PollValue).options ?? []).filter((__, j) => j !== i) })}
                        />
                    )}
                </Row>
            ))}
            {value.options.length < 10 && (
                <View className="items-start">
                    <NeoButton style="borderless" controlSize="small" image="Plus" label={t('Add answer')} onPress={() => set({ options: [...((getValues(name) as PollValue).options ?? []), ''] })} />
                </View>
            )}
            {Switcher && <Switcher name={`${name}.hidden_results`} type="switcher" format="default" caption={t('Show results only after voting')} value={value.hidden_results ? 1 : 0} />}
            {!!error && <Text accessibilityRole="alert" className="text-sm text-destructive-text">{error}</Text>}
        </View>
    );
}
