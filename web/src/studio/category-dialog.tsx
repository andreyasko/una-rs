/**
 * Dialogs for managing custom Launcher categories, built-in category order/title
 * overrides, and optional per-Studio-role category visibility (`studio.apps`).
 */
import { createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../app/api';
import { t } from '../app/i18n';
import { fieldText } from '../app/problems';
import { me } from '../app/session';
import { may } from './access';
import { focusInvalid, FormDialog, TextField } from './dialogs';
import type { ResolvedCategory, StudioShell } from './launcher';
import { load, type Loaded } from './load';
import { parseOptional } from './numbers';

export type StudioRole = Schemas['StudioRoleInfo'];

/** Loads Studio roles when this admin may list them; returns null otherwise. */
export function useStudioRoles(): Loaded<StudioRole[]> | null {
    return may(me(), 'listStudioRoles') ? load(() => get<StudioRole[]>('/admin/studio/roles')) : null;
}

function slugifyCategoryKey(title: string): string {
    return title
        .toLowerCase()
        .normalize('NFKD')
        .replace(/[^a-z0-9_-]+/g, '_')
        .replace(/^[^a-z]+/, '')
        .replace(/[_-]+$/, '')
        .slice(0, 48);
}

export function CategoryDialog(props: {
    target: ResolvedCategory | 'new' | null;
    shell: StudioShell;
    roles: Loaded<StudioRole[]> | null;
    onClose: () => void;
}): JSX.Element {
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [local, setLocal] = createSignal<Record<string, string>>({});

    const current = () => {
        const x = props.target;
        return x && x !== 'new' ? x : null;
    };
    const isNew = () => props.target === 'new';
    const isBuiltin = () => current()?.builtin ?? false;

    const close = () => {
        setError(null);
        setLocal({});
        props.onClose();
    };

    const fieldError = (name: string) => local()[name] ?? fieldText(error(), name);

    const roleList = () => [...(props.roles?.data() ?? [])].sort((a, b) => a.position - b.position);

    const submit = async (form: FormData) => {
        const target = props.target;
        if (!target) return;
        const text = (name: string) => String(form.get(name) ?? '').trim();
        const problems: Record<string, string> = {};

        const rawTitle = text('title');
        if (!rawTitle && (target === 'new' || !target.builtin)) {
            problems.title = t('web.studio.categories.title_required');
        }

        const rawPos = text('position');
        const parsedPos = parseOptional(rawPos, { integer: true });
        if (parsedPos.error) problems.position = t(parsedPos.error);

        let key = target === 'new' ? text('key') : target.key;
        if (target === 'new' && !key && rawTitle) {
            key = slugifyCategoryKey(rawTitle);
        }
        if (target === 'new' && !/^[a-z][a-z0-9_-]{0,47}$/.test(key)) {
            problems.key = t('web.studio.categories.key_invalid');
        }

        const visible_to_roles = props.roles
            ? form.getAll('visible_to_roles').map(String).filter(Boolean)
            : text('visible_to_roles_text')
                  .split(',')
                  .map((s) => s.trim())
                  .filter(Boolean);

        setLocal(problems);
        if (Object.keys(problems).length > 0) {
            setError(null);
            focusInvalid('category-form');
            return;
        }

        const position = parsedPos.value ?? (target === 'new' ? props.shell.categories().length : target.position);
        const title = rawTitle || null;

        setBusy(true);
        setError(null);
        try {
            if (target === 'new' || !target.stored) {
                await props.shell.createCategory({ key, title, position, visible_to_roles });
            } else {
                await props.shell.updateCategory(target.key, { title, position, visible_to_roles });
            }
            close();
        } catch (e) {
            setError(e);
            focusInvalid('category-form');
        } finally {
            setBusy(false);
        }
    };

    const dialogTitle = () =>
        isNew()
            ? t('web.studio.categories.new')
            : t('web.studio.categories.edit_for', { category: current()?.label ?? '' });

    return (
        <FormDialog
            open={props.target !== null}
            title={dialogTitle()}
            submit={isNew() ? t('web.studio.categories.create') : t('web.save')}
            busy={busy()}
            error={error()}
            onSubmit={(form) => void submit(form)}
            onClose={close}
            ui="category-form"
        >
            <Show when={props.target}>
                <>
                        <TextField
                            name="title"
                            label={t('web.studio.categories.title')}
                            value={current()?.customTitle ?? ''}
                            help={isBuiltin() ? t('web.studio.categories.title_builtin_help') : undefined}
                            required={!isBuiltin()}
                            maxlength={64}
                            error={fieldError('title')}
                        />
                        <Show when={isNew()}>
                            <TextField
                                name="key"
                                label={t('web.studio.categories.key')}
                                help={t('web.studio.categories.key_help')}
                                maxlength={48}
                                error={fieldError('key')}
                            />
                        </Show>
                        <TextField
                            name="position"
                            label={t('web.studio.categories.position')}
                            value={String(current()?.position ?? props.shell.categories().length)}
                            help={t('web.studio.categories.position_help')}
                            inputmode="numeric"
                            error={fieldError('position')}
                        />
                        <fieldset class="setting-group" data-ui="category-visibility">
                            <legend>{t('web.studio.categories.visibility')}</legend>
                            <p class="ui-help">{t('web.studio.categories.visibility_help')}</p>
                            <Show
                                when={props.roles}
                                fallback={
                                    <TextField
                                        name="visible_to_roles_text"
                                        label={t('web.studio.accounts.studio_roles')}
                                        value={(current()?.visibleToRoles ?? []).join(', ')}
                                        help={t('web.studio.categories.roles_keys_help')}
                                        error={fieldError('visible_to_roles')}
                                    />
                                }
                            >
                                <div class="checks">
                                    <For each={roleList()}>
                                        {(role) => (
                                            <label class="check">
                                                <input
                                                    type="checkbox"
                                                    name="visible_to_roles"
                                                    value={role.key}
                                                    checked={current()?.visibleToRoles.includes(role.key) ?? false}
                                                    data-role={role.key}
                                                />
                                                {role.title}
                                            </label>
                                        )}
                                    </For>
                                </div>
                                <Show when={fieldError('visible_to_roles')}>
                                    {(msg) => (
                                        <span class="field-error" data-ui="field-error">
                                            {msg()}
                                        </span>
                                    )}
                                </Show>
                            </Show>
                        </fieldset>
                    </>
            </Show>
        </FormDialog>
    );
}

export function DeleteCategoryDialog(props: {
    target: ResolvedCategory | null;
    shell: StudioShell;
    onClose: () => void;
}): JSX.Element {
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);

    const close = () => {
        setError(null);
        props.onClose();
    };

    const run = async () => {
        const cat = props.target;
        if (!cat) return;
        setBusy(true);
        setError(null);
        try {
            await props.shell.deleteCategory(cat);
            close();
        } catch (e) {
            setError(e);
        } finally {
            setBusy(false);
        }
    };

    const isBuiltin = () => props.target?.builtin ?? false;

    return (
        <FormDialog
            open={props.target !== null}
            title={t(isBuiltin() ? 'web.studio.categories.reset_title' : 'web.studio.categories.delete_title', {
                category: props.target?.label ?? '',
            })}
            description={t(isBuiltin() ? 'web.studio.categories.reset_text' : 'web.studio.categories.delete_text')}
            submit={t(isBuiltin() ? 'web.studio.categories.reset' : 'web.studio.categories.delete')}
            danger
            busy={busy()}
            error={error()}
            onSubmit={() => void run()}
            onClose={close}
            ui="category-delete"
        >
            <></>
        </FormDialog>
    );
}
