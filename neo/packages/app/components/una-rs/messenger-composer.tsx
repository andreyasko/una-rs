/**
 * The messenger's composer on una-rs: the same surface as UNA's send form
 * (`components/forms/messenger.js`): the viewer's avatar bottom-left, an
 * auto-growing input, a button that attaches pictures, and a send button once
 * there is text or a picture. It hands the messenger the form fields UNA's form
 * would (`message`, and for an edit `action` and `message_id`) plus the
 * uploads' ids (`media_ids`), and the messenger posts them as it does on UNA;
 * `lib/una-rs/messenger.ts` turns that into the una-rs call. Pictures upload
 * as they are picked, so sending is one request.
 */
import { useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { NeoButton, TextInputClear } from 'app/design/controls';
import { View } from 'app/design/view';
import { isWeb } from 'app/lib/util';
import { useCurrentUser } from 'app/context/user';
import Profile from 'app/ui/molecules/profile/profile';
import { Text } from 'app/design/typography';
import { MessageInput } from 'app/components/elements/chat/parts/message-input';
import { MediaTiles, usePickAndUpload } from './media';
import { COMPOSER_MAX_PX, useComposerHeight } from 'app/ui/molecules/ai-agent/use-composer-height';

/** As una-rs's default `messages.max_length`. */
const MAX_LENGTH = 4000;
/** As una-rs's limit on uploads per message. */
const MAX_MEDIA = 10;

type KeyEvent = {
    key?: string;
    shiftKey?: boolean;
    isComposing?: boolean;
    nativeEvent?: { key?: string; shiftKey?: boolean; isComposing?: boolean };
    preventDefault?: () => void;
};

export default function RsMessengerComposer({ onFormSubmit, initial = '', fields = {}, autoFocus = false }: {
    onFormSubmit: (formData: FormData) => void;
    /** The text to start from (editing a message). */
    initial?: string;
    /** More form fields to send along (`action`, `message_id`). */
    fields?: Record<string, string>;
    autoFocus?: boolean;
}) {
    const { t } = useTranslation();
    const { currentUser } = useCurrentUser() as { currentUser: any };
    const [draft, setDraft] = useState(initial);
    const inputRef = useRef<any>(null);
    const composer = useComposerHeight(inputRef, draft);
    const text = draft.trim();
    // An edit changes the words only; pictures are attached to new messages.
    const attaches = fields.action !== 'edit';
    const [media, setMedia] = useState<string[]>([]);
    const picks = usePickAndUpload(true, 'image');
    const canSend = (!!text || media.length > 0) && !picks.busy;
    const expanded = composer.isMultiline || media.length > 0;

    const attach = () => void picks.pick((stored) => setMedia((ids) => [...ids, ...stored.map((m) => m.id)].slice(0, MAX_MEDIA)));

    const send = () => {
        if (!canSend) return;
        const form = new FormData();
        form.set('message', text);
        if (media.length) form.set('media_ids', media.join(','));
        for (const [name, value] of Object.entries(fields)) form.set(name, value);
        onFormSubmit(form);
        setDraft('');
        setMedia([]);
    };

    // Enter sends, Shift+Enter breaks the line; IME composition is left alone.
    const onKey = (event: KeyEvent) => {
        if (event?.isComposing || event?.nativeEvent?.isComposing) return;
        const key = event?.nativeEvent?.key || event?.key;
        if (key !== 'Enter' || event?.shiftKey || event?.nativeEvent?.shiftKey) return;
        event.preventDefault?.();
        send();
    };

    return (
        <MessageInput
            expanded={expanded}
            header={media.length || picks.error ? (
                <View className="gap-1 px-2.5 pt-2.5">
                    <MediaTiles ids={media} picks={picks} onRemove={(id) => setMedia((ids) => ids.filter((i) => i !== id))} />
                    {!!picks.error && <Text accessibilityRole="alert" className="text-sm text-destructive-text">{picks.error}</Text>}
                </View>
            ) : null}
            avatar={currentUser ? (
                <Profile {...currentUser} url_avatar={currentUser.avatar} displayType="unit_wo_info" displaySize="sm" />
            ) : null}
            actions={(
                <>
                    {attaches && media.length < MAX_MEDIA && (
                        <NeoButton
                            style="borderless"
                            borderShape="circle"
                            controlSize="small"
                            image="ImagePlus"
                            accessibilityLabel={t('Add images')}
                            loading={picks.busy}
                            disabled={picks.busy}
                            onPress={attach}
                        />
                    )}
                    {canSend && (
                        <NeoButton
                            style="glassProminent"
                            borderShape="circle"
                            controlSize="small"
                            image="ArrowUp"
                            accessibilityLabel={t('Send')}
                            onPress={send}
                        />
                    )}
                </>
            )}
        >
            <View className="w-full">
                <TextInputClear
                    ref={inputRef}
                    multiline
                    value={draft}
                    onChangeText={setDraft}
                    maxLength={MAX_LENGTH}
                    autoFocus={autoFocus}
                    accessibilityLabel={t('Message')}
                    placeholder={t('Message')}
                    onContentSizeChange={composer.onContentSizeChange}
                    className="w-full bg-transparent border-0 shadow-none outline-none ring-0 rounded-none p-0 min-h-0 leading-5 text-base text-card-foreground placeholder:text-muted-foreground resize-none web:overflow-y-auto web:focus:outline-none web:focus:ring-0 web:focus:border-0 web:focus-visible:outline-none web:focus-visible:ring-0 web:focus-visible:border-0 web:focus-visible:shadow-none web:focus-visible:bg-transparent"
                    style={{
                        // web-only `outline` / `boxShadow`, as in the agent composer
                        ...({ outline: 'none', boxShadow: 'none' } as object),
                        height: composer.height,
                        maxHeight: COMPOSER_MAX_PX,
                        padding: 0,
                        margin: 0,
                        // Room for the buttons beside a one-line input.
                        paddingRight: expanded ? 0 : (attaches ? 40 : 0) + (canSend ? 40 : 0),
                        textAlignVertical: composer.isMultiline ? 'top' : 'center',
                    }}
                    onKeyDown={isWeb ? onKey : undefined}
                    onKeyPress={isWeb ? undefined : onKey}
                    blurOnSubmit={false}
                    returnKeyType="default"
                    {...(isWeb ? { rows: 1 } : { scrollEnabled: composer.scrollEnabled })}
                />
            </View>
        </MessageInput>
    );
}
