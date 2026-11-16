/**
 * Forms from una-rs (`/forms/{name}`): the request body's JSON Schema with a
 * widget per field, drawn with NEO's own form fields and submitted to the
 * form's action. Sign-in continues to the two-factor form when una-rs asks for
 * a code; edit forms come with the item's values and send only what changed.
 */
import { createElement, useMemo, useState, type ComponentType, type ReactNode } from 'react';
import { Platform, Share } from 'react-native';
import { FormProvider, useForm } from 'react-hook-form';
import { useQueries, useQuery, useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { components } from 'app/components/registry';
import { useCurrentUser } from 'app/context/user';
import { NeoButton, NeoButtonLink } from 'app/design/controls';
import { Text } from 'app/design/typography';
import { Row, View } from 'app/design/view';
import { redirectTo, useLocalSearchParams, useRouter } from 'app/lib/hooks/router';
import { playCue } from 'app/lib/sound';
import { getPath, paths, type Schema, type TypedBlock } from 'app/lib/una-rs/client';
import { takeSeededForm } from 'app/lib/una-rs/seed';
import { unaRsRequest } from 'app/lib/una-rs/http';
import { send as sendWrite } from 'app/lib/una-rs/pending';
import { refreshLists } from 'app/lib/una-rs/actions';
import { useCatalog } from 'app/lib/una-rs/use-catalog';
import { choicesKey } from 'app/lib/una-rs/my-groups';
import { toUser } from 'app/lib/una-rs/page';
import { SESSION_CLIENT, saveSession } from 'app/lib/una-rs/session';
import { lineParts } from 'app/lib/una-rs/page';
import { resolveLabelStyle, type FormRequiredMark } from 'app/lib/form/label-style';
import AuthBlockPart from 'app/ui/molecules/auth/auth-block-part';
import BlockNotice from 'app/ui/molecules/page/block-notice';
import { EMPTY_POLL, RsPollField, pollBody } from './attachments';
import { ProfileImages, RsMediaField, type Accept } from './media';

type FormDoc = Schema<'Form'>;
type Widget = Schema<'Widget'>;
type Problem = Schema<'Problem'>;

type Prop = {
    type?: string | string[];
    enum?: string[];
    format?: string;
    $ref?: string;
    oneOf?: Prop[];
    anyOf?: Prop[];
    maxLength?: number;
    default?: unknown;
};

type FieldDesc = {
    name: string;
    widget: Widget | 'unsupported';
    prop: Prop;
    nullable: boolean;
    required: boolean;
    options?: string | null;
    /** For media fields: what may be uploaded. */
    accept?: Accept;
    /** A link on the field's label line ("Forgot password?"). */
    link?: Schema<'FieldLink'> | null;
};

/** A property's schema with `$ref`s followed and `null` alternatives folded into `nullable`. */
function resolveProp(schema: any, start: Prop): { prop: Prop; nullable: boolean } {
    let prop = start ?? {};
    // A default sits next to a `$ref`, not in the referenced type.
    const fallback = prop.default;
    let nullable = false;
    for (let depth = 0; depth < 5; depth++) {
        if (prop.$ref) {
            prop = schema.$defs?.[prop.$ref.split('/').pop() ?? ''] ?? {};
            continue;
        }
        const alternatives = prop.oneOf ?? prop.anyOf;
        if (alternatives) {
            const real = alternatives.filter((p) => p.type !== 'null');
            nullable ||= real.length < alternatives.length;
            prop = real[0] ?? {};
            continue;
        }
        break;
    }
    if (Array.isArray(prop.type)) {
        nullable ||= prop.type.includes('null');
        prop = { ...prop, type: prop.type.find((t) => t !== 'null') };
    }
    if (prop.default === undefined && fallback !== undefined) prop = { ...prop, default: fallback };
    return { prop, nullable };
}

function inferWidget(prop: Prop): FieldDesc['widget'] {
    if (prop.enum) return 'select';
    if (prop.type === 'boolean') return 'toggle';
    if (prop.type === 'integer' || prop.type === 'number') return 'number';
    if (prop.format === 'date-time') return 'date_time';
    if (prop.type === 'string') return 'text';
    return 'unsupported';
}

/** The form's fields in display order: hinted ones first, then the rest of the schema. */
function describe(form: FormDoc): FieldDesc[] {
    const schema = form.schema as any;
    const properties: Record<string, Prop> = schema.properties ?? {};
    const required = new Set<string>(schema.required ?? []);
    const hinted = form.fields.map((h) => h.field);
    const names = [...hinted, ...Object.keys(properties).filter((n) => !hinted.includes(n))];
    return names
        .filter((name) => properties[name])
        .map((name) => {
            const hint = form.fields.find((h) => h.field === name);
            const { prop, nullable } = resolveProp(schema, properties[name]!);
            return {
                name,
                widget: hint?.widget ?? inferWidget(prop),
                prop,
                nullable,
                required: required.has(name),
                options: hint?.options,
                accept: hint?.accept as Accept | undefined,
                link: hint?.link ?? null,
            };
        });
}

/** Fields drawn here. */
const SHOWN: ReadonlySet<FieldDesc['widget']> = new Set([
    'text', 'textarea', 'rich_text', 'email', 'password', 'number', 'toggle', 'date_time', 'select', 'context', 'media', 'poll',
]);

/** The viewer's time zone as the tz database names it (`Europe/Berlin`), or nothing. */
function localZone(): string | undefined {
    try {
        return Intl.DateTimeFormat().resolvedOptions().timeZone || undefined;
    } catch {
        return undefined;
    }
}

/** "body_html" → "Body", "category_id" → "Category". */
function humanize(name: string): string {
    const words = name.replace(/_(html|id|ids)$/, '').replace(/_/g, ' ');
    return words.charAt(0).toUpperCase() + words.slice(1);
}

/** An ISO time as the "YYYY-MM-DD HH:MM" NEO's date picker keeps, in local time. */
function toPickerTime(iso: unknown): string {
    if (typeof iso !== 'string' || !iso) return '';
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return '';
    const pad = (n: number) => String(n).padStart(2, '0');
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** A field's value as NEO's field component takes it. */
function toFieldValue(field: FieldDesc, value: unknown): unknown {
    if (field.widget === 'poll') return EMPTY_POLL;
    if (field.widget === 'toggle') return value ? 1 : 0;
    if (field.widget === 'media' && field.prop.type === 'array') return Array.isArray(value) ? value.map(String) : [];
    if (field.widget === 'date_time') return toPickerTime(value);
    if (value === null || value === undefined) return '';
    return typeof value === 'number' ? String(value) : value;
}

/** A field's value as una-rs takes it; `undefined` leaves it out. */
function toBodyValue(field: FieldDesc, value: unknown): unknown {
    if (field.widget === 'poll') return pollBody(value);
    if (field.widget === 'toggle') return !!Number(value);
    if (field.widget === 'media' && field.prop.type === 'array') return Array.isArray(value) ? value : [];
    const empty = value === undefined || value === null || value === '';
    if (empty) return field.nullable ? null : field.required ? '' : undefined;
    if (field.widget === 'number') return Number(value);
    if (field.widget === 'date_time') {
        const d = new Date(String(value).replace(' ', 'T'));
        return Number.isNaN(d.getTime()) ? undefined : d.toISOString();
    }
    return value;
}

/**
 * A form's words from una-rs's catalog, as UNA's forms word their fields:
 * `form.<form>.<rest>` (`form.groups.new.display_name`), then
 * `form.<module>.<rest>`, which a module's create and edit forms share,
 * then `form.<rest>`, the words every form uses (`form.audience`).
 * `rest` is a field (its label), `<field>.help` (the line under it) or
 * `<field>.<value>` (a choice).
 */
function formWord(messages: Record<string, string>, formName: string, rest: string): string | undefined {
    return messages[`form.${formName}.${rest}`] ?? messages[`form.${formName.split('.')[0]}.${rest}`] ?? messages[`form.${rest}`];
}

/**
 * Choices of a select: the enum in the schema, or the items its `options`
 * endpoint lists. A group picker lists the groups the viewer may post in,
 * and the one already chosen.
 */
function useChoices(fields: FieldDesc[], values: Record<string, unknown>, messages: Record<string, string>, formName: string) {
    const { t } = useTranslation();
    const listed = fields.filter((f) => (f.widget === 'select' || f.widget === 'context') && f.options);
    const results = useQueries({
        queries: listed.map((field) => ({
            queryKey: choicesKey(field.options!),
            queryFn: ({ signal }: { signal?: AbortSignal }) => getPath<any>('/api/v1' + field.options, signal),
            staleTime: 5 * 60_000,
        })),
    });
    return (field: FieldDesc): Record<string, string> => {
        const optional = field.nullable || (!field.required && field.prop.default === undefined);
        const none: Record<string, string> = optional ? { '': t(field.widget === 'context' ? 'Not in a group' : 'None') } : {};
        if (field.prop.enum) {
            return { ...none, ...Object.fromEntries(field.prop.enum.map((v) => [v, formWord(messages, formName, `${field.name}.${v}`) ?? t(humanize(v))])) };
        }
        const body = results[listed.indexOf(field)]?.data;
        let items: any[] = Array.isArray(body) ? body : (body?.items ?? []);
        if (field.widget === 'context') {
            items = items.filter((item) => item.viewer?.can_post || String(item.id) === String(values[field.name] ?? ''));
        }
        const choices: Record<string, string> = {};
        for (const item of items) choices[String(item.id)] = String(item.name ?? item.title ?? item.display_name ?? item.id);
        return { ...none, ...choices };
    };
}

/** NEO's form field for a una-rs widget, and the props it takes. */
function fieldElement(field: FieldDesc, base: Record<string, unknown>, choices: Record<string, string>, formName: string) {
    const fields = components['form-field'] as Record<string, ComponentType<any>>;
    switch (field.widget) {
        case 'password':
            return { Field: fields.password, props: { ...base, type: 'password' } };
        case 'textarea':
            return { Field: fields.textarea, props: { ...base, type: 'textarea', html: 0 } };
        case 'rich_text':
            return { Field: fields.textarea, props: { ...base, type: 'textarea', html: 1, form_name: formName } };
        case 'toggle':
            return { Field: fields.switcher, props: { ...base, type: 'switcher' } };
        case 'select':
            return { Field: fields.select, props: { ...base, type: 'select', values: choices } };
        case 'context':
            return { Field: fields.select, props: { ...base, type: 'select', values: choices } };
        case 'date_time':
            return { Field: fields.datetime, props: { ...base, type: 'datetime' } };
        default: {
            const type = field.widget === 'email' ? 'email' : field.widget === 'number' ? 'number' : 'text';
            return { Field: fields.text, props: { ...base, type: 'text', attrs: { type, ...(field.prop.maxLength ? { maxLength: field.prop.maxLength } : {}) } } };
        }
    }
}

type Submitted = { status: number; body: any };

/**
 * On web, a real `<form>` so Enter in a field submits (with a hidden submit
 * button, which browsers need for that); native fields submit from the
 * keyboard's return key instead (`handleSubmit`).
 */
function SubmitOnEnter({ onSubmit, children }: { onSubmit: () => void; children: ReactNode }) {
    if (Platform.OS !== 'web') return <>{children}</>;
    return createElement(
        'form',
        { onSubmit: (event: { preventDefault: () => void }) => { event.preventDefault(); onSubmit(); }, noValidate: true },
        children,
        createElement('button', { type: 'submit', hidden: true, tabIndex: -1, 'aria-hidden': true }),
    );
}

/**
 * English for a few codes, used until una-rs's catalog (`problem.<code>`)
 * has arrived or when it has no message for one.
 */
const MESSAGES: Record<string, string> = {
    invalid_credentials: 'The email or password is wrong.',
    invalid_code: 'That code didn\'t work. Check it and try again.',
    invalid_token: 'This sign-in took too long. Start again.',
    account_suspended: 'This account is suspended.',
    registration_closed: 'New accounts aren\'t open right now.',
    invite_required: 'Joining needs an invitation.',
    invite_invalid: 'This invitation has expired or was already used.',
    email_domain_blocked: 'Use another email address.',
    spam: 'This looks like spam, so it wasn\'t posted.',
    email_taken: 'An account with this email already exists.',
    handle_taken: 'This handle is taken.',
    rate_limited: 'Too many attempts. Try again later.',
    wrong_password: 'That isn\'t your current password.',
    last_admin: 'You\'re the site\'s only administrator. Make someone else an administrator before deleting your account.',
};

const ACCOUNT_FORMS = ['identity.login', 'identity.two_factor', 'identity.register'];

/** Fields whose label carries the form's mark; toggles, media and polls draw their own label. */
const MARKED: ReadonlySet<FieldDesc['widget']> = new Set(['text', 'textarea', 'rich_text', 'email', 'password', 'number', 'date_time', 'select', 'context']);

/**
 * Which fields carry a mark after their label, as UNA's forms mark the fewer (BxBaseFormView::getRequiredMark):
 * none when every field is required or none is, "(optional)" on the optional ones when they are as few or fewer,
 * an asterisk on the required ones otherwise.
 */
function requiredMark(fields: FieldDesc[]): FormRequiredMark {
    const marked = fields.filter((f) => MARKED.has(f.widget));
    const required = marked.filter((f) => f.required).length;
    const optional = marked.length - required;
    if (!required || !optional) return 'none';
    return optional <= required ? 'optional' : 'required';
}

/**
 * One form: its fields, its submit button and the errors una-rs gave.
 * `hidden` fills fields that aren't shown (the sign-in client, a challenge).
 */
export function RsForm({ form, hidden = {}, preset = {}, submitLabel, fullWidth = false, beforeSubmit, onDone }: {
    form: FormDoc;
    hidden?: Record<string, unknown>;
    /** Starting values of a new item's fields (the group from `?context_id=`). */
    preset?: Record<string, unknown>;
    submitLabel?: string;
    /** The submit button across the form's width, as on the splash. */
    fullWidth?: boolean;
    /** What goes between the fields and the button. */
    beforeSubmit?: ReactNode;
    onDone: (result: Submitted) => void | Promise<void>;
}) {
    const { t } = useTranslation();
    const fields = useMemo(() => describe(form), [form]);
    const shown = fields.filter((f) => SHOWN.has(f.widget));
    const initial = useMemo(
        () =>
            Object.fromEntries(
                shown.map((f) => {
                    const given = form.values ? form.values[f.name] : (preset[f.name] ?? f.prop.default);
                    // A new event starts in the viewer's own time zone.
                    const value = f.name === 'timezone' && !given && !form.values ? localZone() : given;
                    return [f.name, toFieldValue(f, value)];
                }),
            ),
        // eslint-disable-next-line react-hooks/exhaustive-deps -- the form's values, once
        [form],
    );
    const methods = useForm({ mode: 'onChange', defaultValues: initial });
    const messages = useCatalog();
    /** Text for a problem code: una-rs's catalog, then these forms' own English. */
    const say = (code: string, fallback: string) => messages[`problem.${code}`] ?? t(MESSAGES[code] ?? fallback);
    const choices = useChoices(shown, initial, messages, form.name);
    const [formError, setFormError] = useState('');
    const [busy, setBusy] = useState(false);
    const [queued, setQueued] = useState(false);
    const errors = methods.formState.errors;
    // The site's label style (Studio's Designer, or this form's own), and UNA's marks after labels.
    const labelStyle = resolveLabelStyle(form.label_style);
    const mark = requiredMark(shown);

    const submit = methods.handleSubmit(async (data: Record<string, unknown>) => {
        setFormError('');
        const editing = form.method === 'PATCH';
        const body: Record<string, unknown> = {};
        for (const field of fields) {
            if (field.name in hidden) {
                body[field.name] = hidden[field.name];
                continue;
            }
            if (!SHOWN.has(field.widget)) continue;
            const value = toBodyValue(field, data[field.name]);
            if (value === undefined) continue;
            // An edit sends what changed, and a new item what was set: una-rs
            // keeps or defaults the rest.
            const before = editing ? initial[field.name] : toFieldValue(field, field.prop.default);
            const untouched = JSON.stringify(value) === JSON.stringify(toBodyValue(field, before));
            if (untouched && (editing || !field.required)) continue;
            body[field.name] = value;
        }
        setBusy(true);
        setQueued(false);
        let result: Submitted;
        if (editing) {
            // Edits of one's own items wait on the device while offline and
            // go out when the connection is back (lib/una-rs/pending.ts).
            const sent = await sendWrite<any>({ method: 'PATCH', path: form.action, body, slot: 'edit:' + form.action, kind: 'edit' });
            setBusy(false);
            if (sent.status === 'queued') {
                setQueued(true);
                const later = await sent.settled;
                setQueued(false);
                if (later.status === 'sent') return void (await onDone({ status: 200, body: later.data }));
                if (later.status !== 'refused') return;
                result = { status: Number(later.error.status) || 422, body: later.error };
            } else if (sent.status === 'sent') {
                return void (await onDone({ status: 200, body: sent.data }));
            } else if (sent.status === 'refused') {
                result = { status: Number(sent.error.status) || 422, body: sent.error };
            } else {
                return;
            }
        } else {
            result = await unaRsRequest<any>(form.action, { method: form.method, body });
            setBusy(false);
        }
        if (result.status >= 200 && result.status < 300) {
            await onDone(result);
            return;
        }
        playCue('error');
        const problem = result.body as Problem | null;
        let placed = false;
        for (const error of problem?.errors ?? []) {
            const name = error.field.split(/[.[]/)[0] ?? '';
            if (!shown.some((f) => f.name === name)) continue;
            methods.setError(name, { type: error.code, message: MESSAGES[error.code] ? say(error.code, error.message) : t(error.message) });
            placed = true;
        }
        // Conflicts that belong to one field.
        const owners: Record<string, string> = { email_taken: 'email', handle_taken: 'handle', invalid_credentials: 'current_password' };
        const owner = owners[problem?.code ?? ''];
        if (!placed && owner && shown.some((f) => f.name === owner)) {
            // Settings ask only for the current password, so it's that one that's wrong.
            const code = owner === 'current_password' ? 'wrong_password' : problem!.code;
            methods.setError(owner, { type: problem!.code, message: say(code, '') });
            placed = true;
        }
        if (!placed) {
            const code = result.status === 429 ? 'rate_limited' : (problem?.code ?? '');
            setFormError(say(code, 'Something went wrong. Try again.'));
        }
    });

    return (
        <FormProvider {...methods}>
            <SubmitOnEnter onSubmit={() => void submit()}>
                <View className="gap-4">
                    {shown.map((field) => {
                        const base = {
                            name: field.name,
                            format: 'default',
                            label_style: labelStyle,
                            required_mark: mark,
                            caption: formWord(messages, form.name, field.name) ?? (field.widget === 'context' ? t('Group') : t(humanize(field.name))),
                            // On the label's line, or under the field when the label floats (`_field.js`).
                            field_link: field.link ? { href: field.link.path, label: messages[field.link.label_key] ?? t('Forgot password?') } : undefined,
                            info: formWord(messages, form.name, `${field.name}.help`),
                            required: field.required,
                            value: initial[field.name],
                            error: errors[field.name]?.message,
                            handleSubmit: () => void submit(),
                        };
                        if (field.widget === 'media') {
                            return <RsMediaField key={field.name} name={field.name} caption={base.caption} multiple={field.prop.type === 'array'} accept={field.accept} />;
                        }
                        if (field.widget === 'poll') {
                            return <RsPollField key={field.name} name={field.name} error={errors[field.name]?.message as string | undefined} />;
                        }
                        const fieldChoices = choices(field);
                        // No group to post in: nothing to choose.
                        if (field.widget === 'context' && Object.keys(fieldChoices).every((k) => !k)) return null;
                        const { Field, props } = fieldElement(field, base, fieldChoices, form.name);
                        return Field ? <Field key={field.name} {...props} /> : null;
                    })}
                    {formError ? (
                        <Text accessibilityRole="alert" className="text-sm text-destructive-text">{formError}</Text>
                    ) : null}
                    {queued ? (
                        <Text role="status" className="text-sm text-muted-foreground">
                            {t('Saved on this device. It will be sent when you are back online.')}
                        </Text>
                    ) : null}
                    {beforeSubmit}
                    {/* The size NEO's submit field gives a form's button (`size: 'base'`, form-fields/submit.js). */}
                    <NeoButton
                        style="borderedProminent"
                        controlSize="regular"
                        width={fullWidth ? 'fill' : undefined}
                        label={submitLabel ?? t('Save')}
                        loading={busy}
                        disabled={busy}
                        onPress={() => void submit()}
                    />
                </View>
            </SubmitOnEnter>
        </FormProvider>
    );
}

/** The profile a profile form edits, from its action (`/api/v1/profiles/{id}`). */
function profileOf(form: FormDoc): string {
    return /\/profiles\/(\d+)$/.exec(form.action)?.[1] ?? '';
}

/** Where a module's items live, for going to the one a form made or edited. */
function itemPath(formName: string, body: any): string {
    const module = formName.split('.')[0];
    // Photos and files are one item per upload, and additions to an album a list.
    if (Array.isArray(body)) {
        if (formName === 'albums.add') return body[0]?.album_id ? paths.album(String(body[0].album_id)) : '/albums';
        if (body.length !== 1) return `/${module}`;
        body = body[0];
    }
    const id = body?.id ? String(body.id) : '';
    if (!id) return '/';
    if (module === 'photos') return paths.photo(id);
    if (module === 'videos') return paths.video(id);
    if (module === 'files') return paths.file(id);
    if (module === 'albums') return paths.album(id);
    if (module === 'events') return paths.event(id);
    if (module === 'posts') return paths.post(id);
    if (module === 'discussions') return paths.discussion(id);
    if (module === 'groups') return paths.group(id);
    if (module === 'identity') return paths.profile(id);
    return '/';
}

/** The page's query (`?token=` from an emailed link), on web and native. */
function useQueryValues(): Record<string, string> {
    const params = useLocalSearchParams() as Record<string, unknown>;
    if (Platform.OS === 'web') {
        const href = typeof params.url === 'string' ? params.url : '';
        return Object.fromEntries(new URL(href || '/', 'http://localhost').searchParams);
    }
    return Object.fromEntries(Object.entries(params).filter((e): e is [string, string] => typeof e[1] === 'string'));
}

/** A path on this site to go to, or `/`: never another site (`//host`, `https:`). */
function localPath(value: string | undefined): string {
    return value && value.startsWith('/') && !value.startsWith('//') && !value.includes('\\') ? value : '/';
}

/** What the page says once these forms went through. */
const DONE: Record<string, string> = {
    'identity.verify_email': 'Your email address is confirmed.',
    'identity.forgot_password': 'If an account uses that address, we\'ve emailed it a link to set a new password.',
    'identity.reset_password': 'Your password is changed. Sign in with the new one.',
    'invites.request': 'Thanks. We\'ll email you if your request is approved.',
    'identity.email': 'Your email address is changed. Open the link we\'ve sent to the new address to confirm it.',
    'identity.password': 'Your password is changed. Your other devices are signed out.',
};

const SUBMIT_LABELS: Record<string, string> = {
    'identity.verify_email': 'Confirm email',
    'identity.forgot_password': 'Send link',
    'identity.reset_password': 'Set password',
    'identity.login': 'Log in',
    'identity.two_factor': 'Continue',
    'identity.register': 'Create account',
    'posts.new': 'Publish',
    'discussions.new': 'Start discussion',
    'groups.new': 'Create group',
    'events.new': 'Create event',
    'invites.invite': 'Invite',
    'invites.request': 'Send request',
    'identity.delete_account': 'Delete account',
};

/**
 * The sign-in form outside a page's block, for NEO's sign-in dialog: with the line
 * to sign up and the notice under it, which a block draws itself (`BlockWrapper`).
 */
export function RsSignInForm({ signUp = true }: { signUp?: boolean } = {}) {
    const { data } = useQuery(['una-rs', 'form', 'identity.login'], async () =>
        (takeSeededForm('identity.login') as FormDoc | undefined) ??
        (await unaRsRequest<FormDoc>('/api/v1/forms/identity.login')).body,
    );
    return data ? <FormBlock block={{ data }} signUp={signUp} standalone /> : null;
}

/**
 * The form's line to the other form and its notice, as a block draws them under it
 * (`AuthBlockPart`, then `BlockNotice` in the footer), for a form drawn outside a block.
 */
function FormLines({ form, signUp }: { form: FormDoc; signUp: boolean }) {
    const messages = useCatalog();
    const notice = lineParts(form.notice, messages);
    const line = signUp ? lineParts(form.switch, messages) : [];
    const at = line.findIndex((part) => part.href);
    const link = line[at];
    return (
        <>
            {link?.href ? (
                <AuthBlockPart auth={{ switch: { text: line.slice(0, at).map((p) => p.text).join('').trim(), action: link.text, url: link.href } }} />
            ) : null}
            {notice.length ? (
                <View className="mt-4 items-center justify-center border-t border-border pt-4">
                    <BlockNotice parts={notice} />
                </View>
            ) : null}
        </>
    );
}

/**
 * The `layout.form` block: a form on its own page (sign-in, sign-up, editors). Its block draws the
 * line to the other form and the notice (`lib/una-rs/page.ts`); `standalone` draws them here.
 * `compact` (the splash, the sign-in and sign-up pages): the button across the form.
 */
export function FormBlock({ block, signUp = true, compact = false, standalone = false }: { block: Pick<TypedBlock<'layout.form'>, 'data'>; signUp?: boolean; compact?: boolean; standalone?: boolean }) {
    const { t } = useTranslation();
    const router = useRouter();
    const { currentUser, setCurrentUser } = useCurrentUser();
    const qc = useQueryClient();
    const query = useQueryValues();
    // An invitation link: tell people whether it still works (and mark it seen).
    const inviteCode = block.data?.name === 'identity.register' ? query.invite : undefined;
    const invited = useQuery(['una-rs', 'invite-check', inviteCode], async () => {
        const r = await unaRsRequest<Schema<'InviteCheck'>>('/api/v1/invites/check', { method: 'POST', body: { code: inviteCode } });
        return r.status === 200 ? r.body : null;
    }, { enabled: !!inviteCode, staleTime: Infinity });
    const [step, setStep] = useState<{ form: FormDoc; hidden: Record<string, unknown> } | null>(null);
    const [done, setDone] = useState('');
    const [invite, setInvite] = useState<{ link: string; email?: string | null } | null>(null);
    const form = step?.form ?? block.data;
    if (!form) return null;
    if (invite) return <InviteSent {...invite} onAgain={() => setInvite(null)} />;
    if (done) {
        return (
            <View className="gap-4">
                <Text accessibilityRole="alert" className="text-base text-foreground">{t(DONE[done] ?? '')}</Text>
                <NeoButton
                    style="borderedProminent"
                    label={currentUser ? t('Continue') : t('Sign in')}
                    onPress={() => (currentUser ? redirectTo(router, '/') : router.push('/login'))}
                />
            </View>
        );
    }
    if (!form.allowed) {
        return <Text className="text-sm text-muted-foreground">{t('You can\'t use this form.')}</Text>;
    }

    /** A session from sign-in or sign-up: the app now acts as that viewer, back where `?next=` says. */
    const signedIn = async (session: Schema<'SessionInfo'> | undefined) => {
        playCue('success', { emphasis: 'subtle' });
        const next = localPath(query.next);
        if (Platform.OS === 'web') {
            // A full navigation: every cached page and list was the guest's.
            redirectTo(router, next);
            return;
        }
        await saveSession(session?.token ?? null);
        const me = await unaRsRequest<Schema<'Me'>>('/api/v1/me');
        setCurrentUser(me.status === 200 ? (toUser(me.body) ?? false) : false);
        router.replace(next);
    };

    const onDone = async ({ body }: Submitted) => {
        if (form.name === 'identity.login' || form.name === 'identity.two_factor') {
            if (body?.status === 'two_factor_required') {
                const next = await unaRsRequest<FormDoc>('/api/v1/forms/identity.two_factor');
                if (next.body) setStep({ form: next.body, hidden: { challenge: body.challenge } });
                return;
            }
            return signedIn(body?.session);
        }
        if (form.name === 'identity.register') return signedIn(body?.session);
        playCue('success', { emphasis: 'subtle' });
        if (form.name === 'invites.invite') {
            setInvite({ link: body?.link ?? '', email: body?.invite?.email });
            await refreshLists(qc, (endpoint) => endpoint.includes('/invites'));
            return;
        }
        if (form.name === 'identity.delete_account') {
            // Every session ended with the account, this one too.
            await saveSession(null);
            if (Platform.OS === 'web') {
                redirectTo(router, '/');
                return;
            }
            setCurrentUser(false);
            router.replace('/');
            return;
        }
        if (DONE[form.name]) {
            if (form.name === 'identity.verify_email' && currentUser) setCurrentUser({ confirmed: true });
            if (form.name === 'identity.email' && currentUser) setCurrentUser({ confirmed: false });
            // A new password ends every session, this one too.
            if (form.name === 'identity.reset_password') {
                await saveSession(null);
                setCurrentUser(false);
            }
            setDone(form.name);
            return;
        }
        router.push(itemPath(form.name, body));
    };

    // Hidden fields an emailed link carries (`token`), then the ones the app sets.
    const fromLink = Object.fromEntries(
        form.fields.filter((f) => f.widget === 'hidden' && query[f.field]).map((f) => [f.field, query[f.field]]),
    );
    const hidden: Record<string, unknown> = { ...fromLink, client: SESSION_CLIENT, ...(step?.hidden ?? {}) };
    // "Post in this group" links name the group.
    const preset = Object.fromEntries(
        form.fields.filter((f) => f.widget === 'context' && query[f.field]).map((f) => [f.field, query[f.field]]),
    );
    return (
        // The lines under a form drawn outside a block sit outside the column's gap, as a block's
        // own (BlockContent, then BlockFooter) do: their own top spacing is the whole gap.
        <View>
            <View className="gap-4">
                {step && form.name === 'identity.two_factor' ? (
                    <Text className="text-sm text-muted-foreground">
                        {t('Enter the code from your authenticator app, or a recovery code.')}
                    </Text>
                ) : null}
                {form.name === 'identity.profile' && profileOf(form) ? <ProfileImages profileId={profileOf(form)} /> : null}
                {invited.data ? (
                    <Text accessibilityRole={invited.data.valid ? undefined : 'alert'} className={`text-sm ${invited.data.valid ? 'text-muted-foreground' : 'text-destructive-text'}`}>
                        {invited.data.valid ? t('You were invited. Create your account to join.') : t(MESSAGES.invite_invalid!)}
                    </Text>
                ) : null}
                <RsForm
                    key={form.name}
                    form={form}
                    hidden={hidden}
                    preset={preset}
                    submitLabel={t(SUBMIT_LABELS[form.name] ?? 'Save')}
                    // Sign-in and sign-up span their thin column, as UNA's do.
                    fullWidth={compact || ACCOUNT_FORMS.includes(form.name)}
                    onDone={onDone}
                />
                {!compact && form.name === 'identity.register' && !hidden.invite ? (
                    <View className="items-start">
                        <NeoButtonLink style="link" label={t('Request an invitation')} href="/request-invite" />
                    </View>
                ) : null}
            </View>
            {/* "Forgot password?" is on the Password field's label line (its `link`). */}
            {standalone ? <FormLines form={form} signUp={signUp} /> : null}
        </View>
    );
}

/** After inviting: the link to share, copied on web and shared from the phone. */
function InviteSent({ link, email, onAgain }: { link: string; email?: string | null; onAgain: () => void }) {
    const { t } = useTranslation();
    const [copied, setCopied] = useState(false);
    const web = Platform.OS === 'web';
    const copy = async () => {
        if (!web) {
            await Share.share({ message: link });
            return;
        }
        await navigator.clipboard.writeText(link);
        setCopied(true);
    };
    return (
        <View className="gap-3">
            <Text accessibilityRole="alert" className="text-base text-foreground">
                {email ? t('Invitation sent to {{email}}. You can also share this link:', { email }) : t('Share this link. It works once.')}
            </Text>
            <Text selectable className="rounded-lg bg-muted p-3 text-sm text-foreground">{link}</Text>
            <Row className="gap-2">
                <NeoButton
                    style="borderedProminent"
                    image={copied ? 'Check' : web ? 'Copy' : 'Share'}
                    label={copied ? t('Copied') : web ? t('Copy link') : t('Share link')}
                    onPress={() => void copy()}
                />
                <NeoButton style="bordered" label={t('Invite someone else')} onPress={onAgain} />
            </Row>
        </View>
    );
}
