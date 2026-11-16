/**
 * The `fields.profile_info` block: a profile's fields the viewer may see
 * (`GET /profiles/{id}/info`), drawn as UNA's Info block is in NEO
 * (`components/elements/entity-info.js`): an icon and the field's label in a
 * third of the row, the value beside it. una-rs sends typed values and catalog
 * keys, worded and formatted here in the viewer's language.
 */
import { useTranslation } from 'react-i18next';
import { Text } from 'app/design/typography';
import { Row, View } from 'app/design/view';
import { Icon } from 'app/ui/atoms/icon';
import { appSetting } from 'app/lib/util';
import type { BlockData, Schema } from 'app/lib/una-rs/client';
import { useCatalog } from 'app/lib/una-rs/use-catalog';
import { valueText } from 'app/lib/una-rs/fields';
import { RsHtml } from './common';

type Audience = Schema<'FieldAudience'>;

/** UNA's info icons for its standard fields (entity-info.js), and the default for the rest. */
const ICONS: Record<string, string> = {
    gender: 'VenusAndMars',
    birthday: 'Cake',
    last_name: 'Signature',
    first_name: 'Signature',
    fullname: 'Signature',
    location: 'MapPin',
    city: 'MapPin',
    country: 'Globe',
    website: 'Globe',
    email: 'Mail',
    phone: 'Phone',
    org_cat: 'Folder',
};

/** Who sees a value, as the owner is shown it beside the value. */
export const AUDIENCE_ICONS: Record<Audience, string> = {
    public: 'Globe',
    members: 'Users',
    followers: 'UserCheck',
    friends: 'Handshake',
    private: 'Lock',
};

/** English for the audiences until the catalog (`form.audience.<value>`) has arrived. */
export const AUDIENCE_WORDS: Record<Audience, string> = {
    public: 'Public',
    members: 'Members',
    followers: 'Followers',
    friends: 'Friends',
    private: 'Only me',
};

/** "last_name" → "Last name": a field the catalog has no words for yet. */
function humanize(name: string): string {
    const words = name.replace(/_/g, ' ');
    return words.charAt(0).toUpperCase() + words.slice(1);
}

export function ProfileInfoView({ data }: { data: BlockData['fields.profile_info'] }) {
    const { t, i18n } = useTranslation();
    const messages = useCatalog();
    const locale = i18n.language || 'en';
    const defaultIcon = appSetting('entry', 'default_info_icon') as string | undefined;
    if (!data.fields.length) return null;
    return (
        <View className="gap-1">
            {data.fields.map((field) => {
                const icon = ICONS[field.name] ?? defaultIcon;
                const label = messages[field.label_key] ?? t(humanize(field.name));
                const text = valueText(field, messages, locale, [t('Yes'), t('No')]);
                const wide = field.value.type === 'rich_text' || field.value.type === 'textarea';
                const audience = field.audience;
                return (
                    <View key={field.name} className={(wide ? '' : 'flex-row items-center flex-wrap ') + 'gap-2'}>
                        <Row className="items-center gap-2 flex-none w-1/3">
                            {icon ? (
                                <View className="text-secondary-foreground overflow-hidden items-center justify-center w-5 h-5">
                                    <Icon icon={icon} size={16} />
                                </View>
                            ) : null}
                            <View className="flex-auto">
                                <Text className="text-sm leading-tight text-secondary-foreground ellipsis">{label}</Text>
                            </View>
                        </Row>
                        <Row className="flex-auto items-center gap-1.5 min-w-0">
                            {text === null && field.value.type === 'rich_text' ? (
                                <RsHtml html={field.value.value_html} />
                            ) : (
                                <Text className={'text-sm text-foreground px-1 ' + (wide ? 'whitespace-pre-line' : '')}>{text}</Text>
                            )}
                            {/* The owner is told who sees each value. */}
                            {audience ? (
                                <View accessibilityLabel={messages[`form.audience.${audience}`] ?? t(AUDIENCE_WORDS[audience])} className="text-muted-foreground">
                                    <Icon icon={AUDIENCE_ICONS[audience]} size={12} />
                                </View>
                            ) : null}
                        </Row>
                    </View>
                );
            })}
        </View>
    );
}
