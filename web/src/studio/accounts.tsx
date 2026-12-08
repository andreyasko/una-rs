/**
 * Studio > Accounts: find accounts (`listAccounts`: an exact email, which
 * una-rs records as a lookup of the account, or @handle, or everyone
 * holding a role or a Studio role, newest first, a page at a time by its
 * cursor; or a person found by name with the people
 * search, `GET /search/profiles`, whose handle is then the account's
 * search) and change what they hold in place: member
 * roles (`grantRole`, `revokeRole`) and, for `studio.roles`, Studio roles
 * (`grantStudioRole`, `revokeStudioRole`), each with an optional end.
 * The rules about owners are una-rs's and shown as it answers them, beside
 * the account: only another owner gives or takes `owner` (`owners_only`),
 * the site keeps an owner (`last_owner`), and a change needs a recent
 * confirmation, which the frame's dialog asks for. Taking a role from
 * one's own account asks first: it may close the screen it is on. An end
 * is a date and time in the viewer's zone.
 */
import { createMemo, createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../app/api';
import { send } from '../app/send';
import { catalog, t } from '../app/i18n';
import { people, SEARCH_MIN_LENGTH } from '../app/search';
import { AsyncCombobox } from '../ui/combobox';
import { notify } from '../app/notify';
import { me } from '../app/session';
import { ChoiceControl } from '../ui/form-controls';
import { isOwner, may } from './access';
import { FormDialog } from './dialogs';
import { load, ProblemNote, Waiting, when } from './load';

// `email_shown` is in openapi.json; the generated client gains it when it is regenerated with the merge.
type Account = Schemas['AdminAccount'] & { email_shown?: boolean };
type Page = Omit<Schemas['Page_AdminAccount'], 'items'> & { items: Account[] };
type Role = Schemas['RoleInfo'];
type StudioRole = Schemas['StudioRoleInfo'];

type Filter = { q: string; role: string; studio_role: string };

const query = (f: Filter, cursor?: string | null) => {
    const p = new URLSearchParams({ limit: '20' });
    if (f.q) p.set('q', f.q);
    if (f.role) p.set('role', f.role);
    if (f.studio_role) p.set('studio_role', f.studio_role);
    if (cursor) p.set('cursor', cursor);
    return `/admin/accounts?${p}`;
};

export function Accounts(): JSX.Element {
    const roles = load(() => get<Role[]>('/admin/roles'));
    const studio = may(me(), 'grantStudioRole');
    const studioRoles = studio ? load(() => get<StudioRole[]>('/admin/studio/roles')) : null;
    const [filter, setFilter] = createSignal<Filter>({ q: '', role: '', studio_role: '' });
    // The roles picked in the filter's selects, searched for when Search is pressed.
    const [picks, setPicks] = createSignal({ role: '', studio_role: '' });
    const [items, setItems] = createSignal<Account[]>([]);
    const [next, setNext] = createSignal<string | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [searched, setSearched] = createSignal(false);
    // The filter is passed in: a signal set just before reads its old value until the update is applied.
    // Only the latest request's answer is shown: a page of "More" that answers after a new search is dropped.
    let seq = 0;
    const fetchPage = async (more: boolean, f: Filter = filter()) => {
        const mine = ++seq;
        setBusy(true);
        setError(null);
        try {
            const page = await get<Page>(query(f, more ? next() : null));
            if (mine !== seq) return;
            setItems(more ? [...items(), ...page.items] : page.items);
            setNext(page.next_cursor ?? null);
            setSearched(true);
        } catch (e) {
            if (mine === seq) setError(e);
        } finally {
            if (mine === seq) setBusy(false);
        }
    };
    queueMicrotask(() => void fetchPage(false));
    const submit = (e: SubmitEvent) => {
        e.preventDefault();
        const form = new FormData(e.currentTarget as HTMLFormElement);
        const text = (name: string) => String(form.get(name) ?? '').trim();
        const f = { q: text('q'), role: text('role'), studio_role: text('studio_role') };
        setFilter(f);
        void fetchPage(false, f);
    };
    /**
     * After a change: the account as una-rs has it now, by its id (its address may be masked).
     * An address the viewer was shown stays shown: reloading by id doesn't search for it again.
     */
    const refresh = async (account: Account) => {
        const page = await get<Page>(`/admin/accounts?id=${encodeURIComponent(account.id)}`);
        const found = page.items.find((a) => a.id === account.id);
        const now = found && account.email_shown && !found.email_shown ? { ...found, email: account.email, email_shown: true } : found;
        setItems(items().map((a) => (a.id === account.id && now ? now : a)));
    };
    const assignable = createMemo(() => (roles.data() ?? []).filter((r) => r.assignable).sort((a, b) => a.position - b.position));
    return (
        <Waiting loaded={roles}>
            <section class="card">
                <AsyncCombobox
                    label={t('web.studio.accounts.find')}
                    placeholder={t('web.studio.accounts.placeholder')}
                    load={people}
                    minLength={SEARCH_MIN_LENGTH}
                    onChange={(o) => {
                        if (!o?.hint) return;
                        const f = { q: o.hint, role: '', studio_role: '' };
                        setFilter(f);
                        setPicks({ role: '', studio_role: '' });
                        void fetchPage(false, f);
                    }}
                    text={{
                        loading: t('web.search.loading'),
                        failed: t('web.search.failed'),
                        count: (n) => t('web.search.people', { count: n }),
                        empty: (q) => t('web.search.empty', { query: q }),
                        prompt: t('web.search.prompt'),
                        show: t('web.search.show'),
                    }}
                />
                <form class="filters" onSubmit={submit} data-ui="accounts-filter" role="search">
                    <label class="ui-field grow">
                        <span class="ui-label">{t('web.studio.accounts.q')}</span>
                        <input class="ui-input small" name="q" value={filter().q} placeholder={t('web.studio.accounts.q_hint')} data-ui="accounts-q" />
                    </label>
                    <ChoiceControl
                        id="accounts-role"
                        name="role"
                        ui="accounts-role"
                        label={t('web.studio.accounts.role')}
                        none={t('web.studio.accounts.any')}
                        size="small"
                        choices={assignable().map((r) => ({ value: r.key, label: `${r.title} (${r.holders})` }))}
                        value={picks().role}
                        onChange={(role) => setPicks({ ...picks(), role })}
                    />
                    <Show when={studioRoles}>
                        {(s) => (
                            <ChoiceControl
                                id="accounts-studio-role"
                                name="studio_role"
                                ui="accounts-studio-role"
                                label={t('web.studio.accounts.studio_role')}
                                none={t('web.studio.accounts.any')}
                                size="small"
                                choices={(s().data() ?? []).map((r) => ({ value: r.key, label: `${r.title} (${r.holders})` }))}
                                value={picks().studio_role}
                                onChange={(studio_role) => setPicks({ ...picks(), studio_role })}
                            />
                        )}
                    </Show>
                    <button type="submit" class="button primary small" aria-disabled={busy() ? 'true' : undefined} data-ui="accounts-search">
                        {t('web.studio.accounts.search')}
                    </button>
                </form>
                <Show when={filter().q && (filter().role || filter().studio_role)}>
                    <p class="muted">{t('web.studio.accounts.q_ignores_roles')}</p>
                </Show>
            </section>
            <ProblemNote error={error()} />
            <Show when={searched()}>
                <p class="muted" role="status" data-ui="accounts-count">
                    {t('web.studio.accounts.shown', { count: items().length })}
                </p>
            </Show>
            <ul class="account-list" data-ui="accounts">
                <For each={items()}>
                    {(a) => <AccountCard account={a} roles={assignable()} studioRoles={studioRoles?.data() ?? null} onChanged={() => refresh(a)} />}
                </For>
            </ul>
            <Show when={next()}>
                <div>
                    <button type="button" class="button" aria-disabled={busy() ? 'true' : undefined} data-ui="accounts-more" onClick={() => !busy() && void fetchPage(true)}>
                        {t('web.studio.accounts.more')}
                    </button>
                </div>
            </Show>
        </Waiting>
    );
}

function AccountCard(props: { account: Account; roles: Role[]; studioRoles: StudioRole[] | null; onChanged: () => Promise<void> }): JSX.Element {
    const [error, setError] = createSignal<unknown>(null);
    const [busy, setBusy] = createSignal(false);
    const [asking, setAsking] = createSignal<{ kind: 'roles' | 'studio-roles'; role: string } | null>(null);
    const locale = () => catalog()?.locale ?? 'en';
    const a = () => props.account;
    const self = () => me()?.account.id === a().id;
    /** Whether the change went through. */
    const run = async (change: () => Promise<unknown>, done: string) => {
        if (busy()) return false;
        setBusy(true);
        setError(null);
        try {
            await change();
            await props.onChanged();
            notify({ title: done, kind: 'success' });
            return true;
        } catch (e) {
            setError(e);
            return false;
        } finally {
            setBusy(false);
        }
    };
    const base = () => `/admin/accounts/${encodeURIComponent(a().id)}`;
    /** A `datetime-local` value, in the viewer's zone, as the instant una-rs takes. */
    const until = (value: FormDataEntryValue | null) => {
        const v = String(value ?? '');
        const at = v ? new Date(v) : null;
        return at && !Number.isNaN(at.getTime()) ? at.toISOString() : null;
    };
    /** Gives the role picked; once given, the select goes back to Choose (the role has left its list). */
    const grant = (kind: 'roles' | 'studio-roles', given: () => void) => async (e: SubmitEvent) => {
        e.preventDefault();
        const form = new FormData(e.currentTarget as HTMLFormElement);
        const role = String(form.get('role') ?? '');
        if (!role) return;
        if (await run(() => send('PUT', `${base()}/${kind}/${encodeURIComponent(role)}`, { expires_at: until(form.get('until')) }), t('web.studio.accounts.granted', { role: titleOf(kind, role) }))) given();
    };
    const revoke = (kind: 'roles' | 'studio-roles', role: string) =>
        run(() => send('DELETE', `${base()}/${kind}/${encodeURIComponent(role)}`), t('web.studio.accounts.revoked', { role: titleOf(kind, role) }));
    /** Taking a role from one's own account asks first; any other account's goes at once. */
    const take = (kind: 'roles' | 'studio-roles', role: string) => (self() ? setAsking({ kind, role }) : void revoke(kind, role));
    const held = () => new Set(a().roles.map((r) => r.role));
    const heldStudio = () => new Set(a().studio_roles.map((r) => r.role));
    const titleOf = (kind: 'roles' | 'studio-roles', key: string) =>
        (kind === 'roles' ? props.roles.find((r) => r.key === key)?.title : props.studioRoles?.find((r) => r.key === key)?.title) ?? key;
    const Chips = (p: { kind: 'roles' | 'studio-roles'; list: Schemas['AssignedRole'][]; label: string }) => (
        <div class="account-roles">
            <span class="eyebrow">{p.label}</span>
            <Show when={p.list.length > 0} fallback={<span class="muted">{t('web.studio.accounts.none')}</span>}>
                <ul class="chips" aria-label={p.label}>
                    <For each={p.list}>
                        {(r) => (
                            <li class="chip" data-ui={p.kind === 'roles' ? 'role-chip' : 'studio-role-chip'} data-role={r.role}>
                                <span>{titleOf(p.kind, r.role)}</span>
                                <Show when={r.expires_at}>
                                    <small class="muted">{t('web.studio.accounts.until', { date: when(r.expires_at, locale()) })}</small>
                                </Show>
                                <Show when={p.kind === 'roles' || props.studioRoles}>
                                    <button
                                        type="button"
                                        class="chip-x"
                                        aria-label={t('web.studio.accounts.take', { role: titleOf(p.kind, r.role) })}
                                        aria-disabled={busy() ? 'true' : undefined}
                                        data-ui="revoke"
                                        onClick={() => !busy() && take(p.kind, r.role)}
                                    >
                                        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
                                            <path d="M18 6 6 18M6 6l12 12" />
                                        </svg>
                                    </button>
                                </Show>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
        </div>
    );
    const Grant = (p: { kind: 'roles' | 'studio-roles'; choices: { key: string; title: string }[]; label: string }) => {
        const [role, setRole] = createSignal('');
        return (
            <Show when={p.choices.length > 0}>
                <form class="grant" onSubmit={(e) => void grant(p.kind, () => setRole(''))(e)} data-ui={p.kind === 'roles' ? 'grant-role' : 'grant-studio-role'}>
                    <ChoiceControl
                        id={`grant-${p.kind}-${a().id}`}
                        name="role"
                        label={p.label}
                        required
                        placeholder={t('web.studio.accounts.choose')}
                        choices={p.choices.map((c) => ({ value: c.key, label: c.title }))}
                        value={role()}
                        onChange={setRole}
                    />
                    <label class="ui-field">
                        <span class="ui-label">{t('web.studio.accounts.ends')}</span>
                        <input class="ui-input" type="datetime-local" name="until" />
                    </label>
                    <button type="submit" class="button small" aria-disabled={busy() ? 'true' : undefined} data-ui="grant">
                        {t('web.studio.accounts.give')}
                    </button>
                </form>
            </Show>
        );
    };
    return (
        <li class="card account" data-ui="account" data-email={a().email}>
            <div class="account-head">
                <strong>{a().display_name ?? t('web.studio.accounts.no_profile')}</strong>
                <Show when={a().handle}>
                    <span class="muted">@{a().handle}</span>
                </Show>
                <span>{a().email}</span>
                <Show when={!a().email_verified}>
                    <span class="chip">{t('web.studio.accounts.unverified')}</span>
                </Show>
                <Show when={a().status !== 'active'}>
                    <span class="chip warn">{t(`web.studio.accounts.status.${a().status}`)}</span>
                </Show>
                <Show when={self()}>
                    <span class="chip accent">{t('web.studio.accounts.you')}</span>
                </Show>
                <span class="muted grow end">{t('web.studio.accounts.joined', { date: when(a().created_at, locale()) })}</span>
            </div>
            <Chips kind="roles" list={a().roles} label={t('web.studio.accounts.member_roles')} />
            <Grant kind="roles" label={t('web.studio.accounts.give_role')} choices={props.roles.filter((r) => !held().has(r.key)).map((r) => ({ key: r.key, title: r.title }))} />
            <Show when={props.studioRoles}>
                {(studio) => (
                    <>
                        <Chips kind="studio-roles" list={a().studio_roles} label={t('web.studio.accounts.studio_roles')} />
                        <Grant kind="studio-roles" label={t('web.studio.accounts.give_studio_role')} choices={studio().filter((r) => !heldStudio().has(r.key)).map((r) => ({ key: r.key, title: r.title }))} />
                        <Show when={!isOwner(me())}>
                            <p class="muted">{t('web.studio.accounts.owner_rule')}</p>
                        </Show>
                    </>
                )}
            </Show>
            <ProblemNote error={error()} ui="account-problem" />
            <FormDialog
                open={asking() !== null}
                title={t('web.studio.accounts.take_own', { role: asking() ? titleOf(asking()!.kind, asking()!.role) : '' })}
                description={t(asking()?.kind === 'studio-roles' ? 'web.studio.accounts.take_own_studio' : 'web.studio.accounts.take_own_member')}
                submit={t('web.studio.accounts.take_own_yes')}
                danger
                busy={busy()}
                error={null}
                onSubmit={() => {
                    const q = asking();
                    setAsking(null);
                    if (q) void revoke(q.kind, q.role);
                }}
                onClose={() => setAsking(null)}
                ui="revoke-own"
            >
                <></>
            </FormDialog>
        </li>
    );
}
