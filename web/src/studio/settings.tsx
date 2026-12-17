/**
 * Studio > Configuration: every settings group the viewer's parts of
 * Studio open (`listSettings` lists only those), as forms made from their
 * schemas (schema-form.tsx) and worded by the catalog. The groups are a
 * list beside the form, with a search over every field's words, so "where
 * is the minimum password length?" is a search, not a tree to know. A save
 * is `updateSettings`; una-rs asks for `/me/confirm` and the frame's
 * dialog takes it from there, with the edit kept. Field errors show by
 * their fields. On a phone the list of groups is a select above the form,
 * so a group's form starts at the top of the page rather than below thirty
 * links. A viewer holding `studio.appearance` and not
 * `studio.configuration` sees `site` with only its default language
 * theirs to change, as una-rs allows them. Unsaved changes are asked
 * about before another group, another page or closing the tab takes them
 * away (unsaved.ts), and what is typed while a save is on its way is
 * among them: the form stays as it is through its own save.
 */
import { createMemo, createSignal, For, onCleanup, Show, untrack } from 'solid-js';
import { useNavigate } from '../app/router';
import type { JSX } from '@solidjs/web';
import { attachGlider } from '../app/glider';
import { get, Problem, type SettingsGroupInfo } from '../app/api';
import { send } from '../app/send';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { me } from '../app/session';
import { reloadNavigation } from '../app/navigation';
import { loadBranding } from '../app/site';
import { holds, may } from './access';
import { FormDialog, TextField } from './dialogs';
import { load, ProblemNote, Waiting } from './load';
import { Revisions } from './revisions';
import { aboutOf, fieldsOf, titleOf } from './words';
import { SchemaForm, type Json, type JsonSchema } from './schema-form';
import { NavArrangementEditor } from './nav-arrangement';
import { useUnsaved } from './unsaved';
import { ChoiceControl } from '../ui/form-controls';
import { Tabs } from '../ui/tabs';

/** Focuses what `find` answers once it is on the page, and has been for `settle` ms; gives up after two seconds. */
function focusWhen(find: () => HTMLElement | null, settle = 0) {
    const until = Date.now() + 2000;
    let seen = 0;
    const tick = () => {
        const el = find();
        if (el && !seen) seen = Date.now();
        if (!el) seen = 0;
        if (el && Date.now() - seen >= settle) return el.focus();
        if (Date.now() < until) requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
}

export function Settings(props: { group?: string }): JSX.Element {
    const groups = load(() => get<SettingsGroupInfo[]>('/admin/settings'));
    const navigate = useNavigate();
    const [tab, setTab] = createSignal(
        !props.group && new URLSearchParams(location.search).get('tab') === 'revisions' ? 'revisions' : 'settings',
    );
    const [revRefresh, setRevRefresh] = createSignal(0);
    const [query, setQuery] = createSignal('');
    const sorted = createMemo(() => [...(groups.data() ?? [])].sort((a, b) => titleOf(a).localeCompare(titleOf(b))));
    const current = () => sorted().find((g) => g.key === props.group) ?? sorted()[0];
    const matches = createMemo(() => {
        const q = query().trim().toLowerCase();
        if (q.length < 2) return [];
        return sorted().flatMap((g) =>
            fieldsOf(g)
                .filter((f) => f.label.toLowerCase().includes(q) || f.help.toLowerCase().includes(q) || f.path.includes(q))
                .map((f) => ({ group: g, ...f })),
        );
    });
    const replace = (saved: SettingsGroupInfo) => groups.set((groups.data() ?? []).map((g) => (g.key === saved.key ? saved : g)));
    const onStaged = () => {
        setRevRefresh((n) => n + 1);
        setTab('revisions');
    };
    let detachNav: (() => void) | undefined;
    onCleanup(() => detachNav?.());
    const settingsPanel = () => (
        <Waiting loaded={groups}>
            <div class="studio-settings" data-ui="settings">
                <nav
                    class="settings-nav card"
                    aria-label={t('web.studio.settings.groups')}
                    data-vt-nav
                    ref={(el: HTMLElement) => {
                        detachNav?.();
                        detachNav = attachGlider(el, '.settings-groups a');
                    }}
                >
                    <label class="ui-field">
                        <span class="ui-label">{t('web.studio.settings.search')}</span>
                        <input class="ui-input" type="search" data-ui="settings-search" value={query()} onInput={(e) => setQuery(e.currentTarget.value)} placeholder={t('web.studio.settings.search_hint')} />
                    </label>
                    <Show
                        when={query().trim().length >= 2}
                        fallback={
                            <>
                                {/* The phone's group picker. It shows the page's group, so after Stay it shows the group the form is of again. */}
                                <ChoiceControl
                                    id="settings-group"
                                    class="studio-settings-select"
                                    ui="settings-select"
                                    label={t('web.studio.settings.group')}
                                    required
                                    choices={sorted().map((g) => ({ value: g.key, label: titleOf(g) }))}
                                    value={current()?.key ?? ''}
                                    onChange={(key) => navigate(`/studio/settings/${key}`)}
                                />
                                <ul class="settings-groups all">
                                    <For each={sorted()}>
                                        {(g) => (
                                            <li>
                                                <a href={`/studio/settings/${g.key}`} aria-current={current()?.key === g.key ? 'page' : undefined} data-ui="settings-group" data-group={g.key}>
                                                    {titleOf(g)}
                                                </a>
                                            </li>
                                        )}
                                    </For>
                                </ul>
                            </>
                        }
                    >
                        <p class="muted" role="status" data-ui="settings-found">
                            {t('web.studio.settings.found', { count: matches().length })}
                        </p>
                        <ul class="settings-groups">
                            <For each={matches()}>
                                {(m) => (
                                    <li>
                                        <a
                                            href={`/studio/settings/${m.group.key}#f-${m.group.key}-${m.path}`}
                                            data-ui="settings-match"
                                            onClick={(e) => {
                                                e.preventDefault();
                                                setQuery('');
                                                navigate(`/studio/settings/${m.group.key}`);
                                                // The form is drawn after the navigation: then focus the field.
                                                focusWhen(() => document.getElementById(`f-${m.group.key}-${m.path}`));
                                            }}
                                        >
                                            {m.label}
                                            <small class="muted"> · {titleOf(m.group)}</small>
                                        </a>
                                    </li>
                                )}
                            </For>
                        </ul>
                    </Show>
                </nav>
                <Show when={current()} fallback={<p class="card muted">{t('web.studio.settings.no_groups')}</p>}>
                    {(g) => (
                        // Drawn again for each group, from what is stored then. Not for a save's answer: the form takes
                        // that itself, as drawn again it lost what was typed while the save was on its way.
                        <For each={[g().key]}>
                            {() => {
                                const group = untrack(g);
                                return <GroupForm group={group} onSaved={replace} onStaged={onStaged} />;
                            }}
                        </For>
                    )}
                </Show>
            </div>
        </Waiting>
    );

    // The tabs are made once and kept: `me()` is asked again after a confirmation, and new tab objects would draw the
    // open group's form again, losing what was typed and the error una-rs answered for it.
    const settingsTab = { value: 'settings', label: t('web.studio.settings.tab_settings'), panel: settingsPanel };
    const revisionsTab = {
        value: 'revisions',
        label: t('web.studio.settings.tab_revisions'),
        panel: () => <Revisions refreshToken={revRefresh()} onApplied={() => void groups.reload()} />,
    };
    const showsRevisions = createMemo(() => may(me(), 'listConfigRevisions'));
    const tabs = createMemo(() => (showsRevisions() ? [settingsTab, revisionsTab] : [settingsTab]));

    return (
        <Show when={showsRevisions()} fallback={settingsPanel()}>
            <Tabs label={t('web.studio.area.settings')} tabs={tabs()} value={tab()} onChange={setTab} />
        </Show>
    );
}

/** `site`'s fields a viewer may change without `studio.configuration`: its default language, with `studio.appearance`. */
const SITE_BY_APPEARANCE = new Set(['default_locale']);

/** A group's form. It keeps what it saved itself, and tells the list (`onSaved`) for the next time the group is opened. */
function GroupForm(props: {
    group: SettingsGroupInfo;
    onSaved: (g: SettingsGroupInfo) => void;
    onStaged: () => void;
}): JSX.Element {
    const valueOf = (g: SettingsGroupInfo) => (g.value ?? {}) as Record<string, Json>;
    const [stored, setStored] = createSignal(valueOf(props.group));
    const localeOnly = () => props.group.key === 'site' && !holds(me(), ['studio.configuration']);
    const [draft, setDraft] = createSignal<Record<string, Json>>(structuredClone(valueOf(props.group)));
    const [error, setError] = createSignal<unknown>(null);
    const [local, setLocal] = createSignal<Record<string, string>>({});
    const [busy, setBusy] = createSignal(false);
    const [staging, setStaging] = createSignal(false);
    const [stageError, setStageError] = createSignal<unknown>(null);
    const [generation, setGeneration] = createSignal(0);
    const changed = () => JSON.stringify(draft()) !== JSON.stringify(stored());
    const canStage = () => !localeOnly() && may(me(), 'createConfigRevision');
    // Another group, another area or closing the tab asks first (unsaved.ts).
    useUnsaved(changed);
    const errors = () => {
        const e = error();
        return e instanceof Problem ? e.errors : [];
    };
    const save = async (e: SubmitEvent) => {
        e.preventDefault();
        if (busy() || !changed()) return;
        if (Object.keys(local()).length > 0) {
            document.querySelector<HTMLElement>('[data-ui="schema-form"] [aria-invalid="true"]')?.focus();
            return;
        }
        setBusy(true);
        setError(null);
        // What is sent, taken once: the viewer may go on typing while una-rs answers.
        const body = draft();
        const json = JSON.stringify(body);
        try {
            const saved = await send<SettingsGroupInfo>('PUT', `/admin/settings/${encodeURIComponent(props.group.key)}`, body);
            const value = valueOf(saved);
            setStored(value);
            props.onSaved(saved);
            // Typed while the save was on its way: kept, and still unsaved, since una-rs didn't get it. Otherwise the
            // form goes on from what una-rs stored, its fields drawn again only if that isn't what was sent.
            if (JSON.stringify(draft()) === json && JSON.stringify(value) !== json) restart(value);
            if (props.group.key === 'site') await loadBranding();
            // The frame's own navigation follows at once here; other tabs ask again when shown (frame/nav.tsx).
            if (props.group.key === 'navigation') void reloadNavigation();
            notify({ title: t('web.saved'), kind: 'success' });
        } catch (err) {
            setError(err);
            // Field errors: focus the first field una-rs named, once the confirm dialog (if it asked) has given focus back.
            if (err instanceof Problem && err.errors.length > 0) {
                focusWhen(() => (document.querySelector('[role=dialog]') ? null : document.querySelector<HTMLElement>('[data-ui="schema-form"] [aria-invalid="true"]')), 150);
            }
        } finally {
            setBusy(false);
        }
    };
    /** Starts the form again from `value`. Its fields are drawn again: some hold what was typed in them (a number, a list's lines). */
    const restart = (value: Record<string, Json>) => {
        setDraft(structuredClone(value));
        setError(null);
        setLocal({});
        setGeneration(generation() + 1);
    };
    const undo = () => restart(stored());
    // The navigation's layouts per audience and screen are a grid of their own (nav-arrangement.tsx), not fieldsets.
    const arranged = () => props.group.key === 'navigation';
    const formSchema = (): JsonSchema => {
        const schema = (props.group.schema ?? {}) as JsonSchema;
        if (!arranged() || !schema.properties) return schema;
        const { member: _m, guest: _g, member_footer: _mf, guest_footer: _gf, member_header: _mh, guest_header: _gh, member_home: _mo, guest_home: _go, ...rest } = schema.properties;
        return { ...schema, properties: rest };
    };
    const stageDraft = async (form: FormData) => {
        if (busy() || !changed()) return;
        const title = String(form.get('title') ?? '').trim();
        const summary = String(form.get('summary') ?? '').trim();
        if (!title) return;
        setBusy(true);
        setStageError(null);
        try {
            await send('POST', '/admin/revisions', {
                title,
                summary,
                operations: [
                    {
                        kind: 'set_setting',
                        group: props.group.key,
                        value_json: JSON.stringify(draft()),
                    },
                ],
            });
            setStaging(false);
            restart(stored());
            notify({ title: t('web.studio.settings.staged'), kind: 'success' });
            props.onStaged();
        } catch (err) {
            setStageError(err);
        } finally {
            setBusy(false);
        }
    };
    return (
        <section class="card studio-settings-form" aria-labelledby="group-title" data-ui="settings-form" data-group={props.group.key}>
            <h2 id="group-title" class="card-title">
                {titleOf(props.group)}
            </h2>
            <Show when={aboutOf(props.group)}>
                <p class="muted">{aboutOf(props.group)}</p>
            </Show>
            <Show when={localeOnly()}>
                <p class="notice" role="note" data-ui="settings-locale-only">
                    {t('web.studio.settings.locale_only')}
                </p>
            </Show>
            <form class="stack" onSubmit={save} novalidate>
                <For each={[generation()]}>
                    {() => <SchemaForm group={props.group.key} schema={formSchema()} value={draft()} onChange={setDraft} errors={errors()} onLocal={setLocal} locked={(name) => localeOnly() && !SITE_BY_APPEARANCE.has(name)} />}
                </For>
                <Show when={arranged()}>
                    <NavArrangementEditor value={draft()} onChange={setDraft} />
                </Show>
                <ProblemNote error={error()} ui="settings-error" />
                <div class="actions start sticky-actions">
                    <button type="submit" class="button primary" aria-disabled={busy() || !changed() ? 'true' : undefined} data-ui="settings-save">
                        {t('web.save')}
                    </button>
                    <Show when={canStage()}>
                        <button
                            type="button"
                            class="button"
                            aria-disabled={busy() || !changed() ? 'true' : undefined}
                            data-ui="settings-stage-revision"
                            onClick={() => {
                                if (busy() || !changed()) return;
                                setStageError(null);
                                setStaging(true);
                            }}
                        >
                            {t('web.studio.settings.stage_revision')}
                        </button>
                    </Show>
                    <button type="button" class="button" aria-disabled={!changed() ? 'true' : undefined} data-ui="settings-undo" onClick={() => changed() && undo()}>
                        {t('web.studio.settings.undo')}
                    </button>
                    <Show when={changed()}>
                        <span class="muted" role="status" data-ui="settings-unsaved">
                            {t('web.studio.settings.unsaved')}
                        </span>
                    </Show>
                </div>
            </form>
            <FormDialog
                open={staging()}
                title={t('web.studio.settings.stage_title')}
                submit={t('web.studio.revisions.create_submit')}
                busy={busy()}
                error={stageError()}
                ui="settings-stage-dialog"
                onClose={() => !busy() && setStaging(false)}
                onSubmit={stageDraft}
            >
                <p class="muted">{t('web.studio.settings.stage_about')}</p>
                <TextField
                    name="title"
                    label={t('web.studio.revisions.field_title')}
                    value={`Update ${titleOf(props.group)}`}
                    required
                    maxlength={120}
                />
                <TextField
                    name="summary"
                    label={t('web.studio.revisions.field_summary')}
                    help={t('web.studio.revisions.field_summary_placeholder')}
                    maxlength={500}
                />
            </FormDialog>
        </section>
    );
}
