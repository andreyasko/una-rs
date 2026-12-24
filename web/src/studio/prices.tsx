/**
 * Studio > Roles > Prices: what members may buy (`listRolePrices`;
 * `createRolePrice`, `updateRolePrice`, `deleteRolePrice`, for
 * `studio.configuration`). A price's amount and term never change: it is
 * switched off and another added, and only one nobody ordered at can be
 * deleted. The amount is typed in the currency's units and sent in its
 * minor units (app/money.ts), and the dialog says back what it read, as
 * members will see it. On a site that takes no payments the prices are kept
 * and a note says that nothing is sold.
 */
import { createEffect, createMemo, createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../app/api';
import { t } from '../app/i18n';
import { decimals, typed } from '../app/money';
import { notify } from '../app/notify';
import { fieldText } from '../app/problems';
import { send } from '../app/send';
import { price as priceWords, withWords } from '../payments/words';
import { ChoiceControl } from '../ui/form-controls';
import { focusInvalid, FormDialog, TextField } from './dialogs';
import { load, ProblemNote, Waiting } from './load';
import { ManageActions, type ManageAction } from './manage';
import { parseNumber } from './numbers';

type Price = Schemas['RolePrice'];
type Role = Schemas['RoleInfo'];
type Unit = Schemas['PeriodUnit'];
const UNITS: Unit[] = ['day', 'week', 'month', 'year'];

const words = (p: Pick<Price, 'amount' | 'currency' | 'period' | 'recurring'>) => priceWords({ ...p, period: p.period ?? null });

/** What was typed as an amount of `currency`, or the words for why it isn't one. */
export function readAmount(raw: string, currency: string): { amount: number; error?: undefined } | { amount?: undefined; error: string } {
    const read = typed(raw, currency);
    if (read.error === undefined) return { amount: read.amount };
    const code = { currency: currency.toUpperCase() };
    if (read.error === 'decimals') return { error: t('web.studio.money.decimals', { ...code, count: decimals(currency) }) };
    if (read.error === 'whole' || read.error === 'last_zero') return { error: t(`web.studio.money.${read.error}`, code) };
    return { error: t({ number: 'web.studio.settings.number', ambiguous: 'web.studio.settings.ambiguous_number', range: 'problem.out_of_range' }[read.error]) };
}

export function RolePrices(): JSX.Element {
    const prices = load(() => withWords(get<Price[]>('/admin/role-prices')));
    const roles = load(() => get<Role[]>('/admin/roles'));
    // Whether any of them is sold here at all: with no provider, una-rs offers none.
    const offers = load(() => get<Schemas['RoleOffer'][]>('/payments/role-prices'));
    const [adding, setAdding] = createSignal(false);
    const [deleting, setDeleting] = createSignal<Price | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    /** A switch's refusal, said over the table: its row has no dialog. */
    const [refused, setRefused] = createSignal<unknown>(null);
    const place = (key: string) => roles.data()?.find((r) => r.key === key)?.position ?? Infinity;
    const title = (key: string) => roles.data()?.find((r) => r.key === key)?.title ?? key;
    const sorted = createMemo(() => [...(prices.data() ?? [])].sort((a, b) => place(a.role) - place(b.role) || a.role.localeCompare(b.role) || a.amount - b.amount));
    const unsold = () => offers.data()?.length === 0 && !!prices.data()?.some((p) => p.active);
    const close = () => {
        setAdding(false);
        setDeleting(null);
        setError(null);
    };
    const change = async (write: () => Promise<unknown>, done: string, fail: (e: unknown) => void) => {
        if (busy()) return;
        setBusy(true);
        setError(null);
        setRefused(null);
        try {
            await write();
            await Promise.all([prices.reload(), offers.reload()]);
            close();
            notify({ title: done, kind: 'success' });
        } catch (e) {
            fail(e);
        } finally {
            setBusy(false);
        }
    };
    const path = (p: Price) => `/admin/role-prices/${encodeURIComponent(p.id)}`;
    const actions = (p: Price): ManageAction[] => {
        const name = { role: title(p.role), price: words(p) };
        const list: ManageAction[] = [
            {
                id: 'switch',
                label: t(p.active ? 'web.studio.prices.switch_off' : 'web.studio.prices.switch_on', name),
                icon: p.active ? 'x' : 'check',
                ui: 'price-switch',
                onClick: () => void change(() => send('PATCH', path(p), { active: !p.active }), t(p.active ? 'web.studio.prices.is_off' : 'web.studio.prices.is_on'), setRefused),
            },
        ];
        if (!p.ordered) list.push({ id: 'delete', label: t('web.studio.prices.delete_named', name), icon: 'delete', danger: true, ui: 'price-delete', onClick: () => setDeleting(p) });
        return list;
    };
    return (
        <Waiting loaded={prices}>
            <Waiting loaded={roles}>
                <div class="stack" data-ui="role-prices">
                    <div class="toolbar">
                        <p class="muted grow">{t('web.studio.prices.about')}</p>
                        <button type="button" class="button primary small" data-ui="price-new" onClick={() => setAdding(true)}>
                            {t('web.studio.prices.new')}
                        </button>
                    </div>
                    <Show when={unsold()}>
                        <p class="notice warn" role="note" data-ui="prices-unsold">
                            {t('web.studio.prices.unsold')}
                        </p>
                    </Show>
                    <ProblemNote error={refused()} ui="price-problem" />
                    <Show when={sorted().length} fallback={<p class="muted" data-ui="prices-none">{t('web.studio.prices.none')}</p>}>
                        <div class="manage-wrap">
                            <div class="table-scroll">
                                <table class="table manage-table" data-ui="prices-table">
                                    <thead>
                                        <tr>
                                            <th scope="col">{t('web.studio.roles.role')}</th>
                                            <th scope="col">{t('web.studio.prices.price')}</th>
                                            <th scope="col">{t('web.studio.prices.state')}</th>
                                            <th scope="col" class="end">
                                                <span class="visually-hidden">{t('web.studio.roles.actions')}</span>
                                            </th>
                                        </tr>
                                    </thead>
                                    <tbody>
                                        <For each={sorted()} keyed={(p) => p.id}>
                                            {(p) => (
                                                <tr data-price={p().id} data-active={p().active ? 'true' : 'false'} aria-busy={busy() ? 'true' : undefined}>
                                                    <th scope="row" class="manage-primary-cell">
                                                        <div class="manage-title">{title(p().role)}</div>
                                                    </th>
                                                    <td data-label={t('web.studio.prices.price')}>
                                                        <div class="manage-copy">
                                                            <span>{words(p())}</span>
                                                            <Show when={p().trial_days || p().immediate}>
                                                                <span class="muted">
                                                                    {[p().trial_days ? t('web.studio.prices.trial', { count: p().trial_days }) : '', p().immediate ? t('web.studio.prices.at_once') : ''].filter(Boolean).join(' · ')}
                                                                </span>
                                                            </Show>
                                                        </div>
                                                    </td>
                                                    <td data-label={t('web.studio.prices.state')}>
                                                        <span class={`u-pill ${p().active ? 'ok' : ''}`}>{t(p().active ? 'web.studio.prices.on' : 'web.studio.prices.off')}</span>
                                                    </td>
                                                    <td class="end manage-actions-cell">
                                                        <ManageActions actions={actions(p())} subject={title(p().role)} />
                                                    </td>
                                                </tr>
                                            )}
                                        </For>
                                    </tbody>
                                </table>
                            </div>
                        </div>
                    </Show>
                </div>
                <PriceForm
                    open={adding()}
                    roles={(roles.data() ?? []).filter((r) => r.assignable && r.active)}
                    currency={sorted()[0]?.currency ?? 'EUR'}
                    busy={busy()}
                    error={error()}
                    onSave={(price) => void change(() => send('POST', '/admin/role-prices', price), t('web.studio.prices.added'), (e) => (setError(e), focusInvalid('price-form')))}
                    onClose={close}
                />
                <FormDialog
                    open={deleting() !== null}
                    title={deleting() ? t('web.studio.prices.delete_named', { role: title(deleting()!.role), price: words(deleting()!) }) : ''}
                    description={t('web.studio.prices.delete_sure')}
                    submit={t('web.studio.prices.delete')}
                    danger
                    busy={busy()}
                    error={error()}
                    onSubmit={() => {
                        const p = deleting();
                        if (p) void change(() => send('DELETE', path(p)), t('web.studio.prices.deleted'), setError);
                    }}
                    onClose={close}
                    ui="price-delete-form"
                >
                    <></>
                </FormDialog>
            </Waiting>
        </Waiting>
    );
}

type NewPrice = Schemas['NewRolePrice'];

function PriceForm(props: { open: boolean; roles: Role[]; currency: string; busy: boolean; error: unknown; onSave: (price: NewPrice) => void; onClose: () => void }): JSX.Element {
    const [unit, setUnit] = createSignal<string>('month');
    const [recurring, setRecurring] = createSignal(false);
    /** The fields as typed so far, for the line that says back what they come to. */
    const [draft, setDraft] = createSignal({ amount: '', currency: '', count: '1' });
    const [local, setLocal] = createSignal<Record<string, string>>({});
    const renews = () => recurring() && unit() !== '';
    const fieldError = (name: string, theirs = name) => local()[name] ?? fieldText(props.error, theirs);
    const preview = () => {
        const { amount, currency, count } = draft();
        const code = (currency || props.currency).trim().toUpperCase();
        if (!/^[A-Z]{3}$/.test(code)) return '';
        const read = typed(amount, code);
        const n = parseNumber(count, { integer: true, min: 1, max: 1000 });
        if (read.error !== undefined || (unit() && n.error !== undefined)) return '';
        return words({ amount: read.amount, currency: code, period: unit() ? { unit: unit() as Unit, count: n.value! } : null, recurring: renews() });
    };
    // Each opening starts afresh: its text fields are made anew, and these with them.
    createEffect(
        () => props.open,
        (open) => {
            if (!open) return;
            setUnit('month');
            setRecurring(false);
            setDraft({ amount: '', currency: '', count: '1' });
            setLocal({});
        },
    );
    const save = (form: FormData) => {
        const text = (name: string) => String(form.get(name) ?? '').trim();
        const problems: Record<string, string> = {};
        const role = text('role');
        if (!role) problems.role = t('problem.required');
        const currency = text('currency').toUpperCase();
        if (!/^[A-Z]{3}$/.test(currency)) problems.currency = t('problem.invalid_currency');
        const amount = readAmount(text('amount'), problems.currency ? 'EUR' : currency);
        if (amount.error !== undefined) problems.amount = amount.error;
        const whole = (name: string, min: number, max: number) => {
            const n = parseNumber(text(name) || (name === 'trial_days' ? '0' : ''), { integer: true, min, max });
            if (n.error !== undefined) problems[name] = t(n.error);
            return n.value ?? 0;
        };
        const period = unit() ? { unit: unit() as Unit, count: whole('count', 1, 1000) } : null;
        const trial_days = renews() ? whole('trial_days', 0, 365) : 0;
        setLocal(problems);
        if (Object.keys(problems).length) return focusInvalid('price-form');
        props.onSave({ role, amount: amount.amount!, currency, period, recurring: renews(), trial_days, immediate: form.get('immediate') === 'on' });
    };
    return (
        <FormDialog
            open={props.open}
            title={t('web.studio.prices.new')}
            submit={t('web.studio.prices.add')}
            busy={props.busy}
            error={Object.keys(local()).length ? null : props.error}
            onSubmit={save}
            onClose={props.onClose}
            ui="price-form"
            noValidate
        >
            <div
                class="price-form"
                onInput={(e: InputEvent) => {
                    const input = e.target as HTMLInputElement;
                    if (['amount', 'currency', 'count'].includes(input.name)) setDraft({ ...draft(), [input.name]: input.value });
                    // Being put right, a field no longer says what was wrong with it.
                    if (local()[input.name]) setLocal(Object.fromEntries(Object.entries(local()).filter(([name]) => name !== input.name)));
                }}
            >
                <ChoiceControl
                    id="price-role"
                    name="role"
                    ui="price-role"
                    label={t('web.studio.roles.role')}
                    required
                    placeholder={t('web.studio.accounts.choose')}
                    choices={props.roles.map((r) => ({ value: r.key, label: r.title }))}
                    error={fieldError('role')}
                />
                <div class="field-row">
                    <TextField name="amount" label={t('web.studio.prices.amount')} inputmode="decimal" error={fieldError('amount')} />
                    <TextField name="currency" label={t('web.studio.prices.currency')} value={props.currency} maxlength={3} error={fieldError('currency')} />
                </div>
                <div class="field-row">
                    <Show when={unit()}>
                        <TextField name="count" label={t('web.studio.prices.count')} value="1" inputmode="numeric" error={fieldError('count', 'period.count')} />
                    </Show>
                    <ChoiceControl
                        id="price-unit"
                        ui="price-unit"
                        label={t('web.studio.prices.term')}
                        none={t('web.studio.prices.unit.for_good')}
                        choices={UNITS.map((u) => ({ value: u, label: t(`web.studio.prices.unit.${u}`) }))}
                        value={unit()}
                        onChange={setUnit}
                    />
                </div>
                <p class="price-preview" role="status" data-ui="price-preview">
                    {preview() ? t('web.studio.prices.preview', { price: preview() }) : ''}
                </p>
                <Show when={unit()}>
                    <label class="ui-field inline">
                        <input type="checkbox" role="switch" class="ui-switch" name="recurring" data-ui="price-recurring" checked={recurring()} onChange={(e) => setRecurring(e.currentTarget.checked)} />
                        <span class="ui-label">{t('web.studio.prices.recurring')}</span>
                    </label>
                </Show>
                <Show when={renews()}>
                    <TextField name="trial_days" label={t('web.studio.prices.trial_days')} help={t('web.studio.prices.trial_help')} value="0" inputmode="numeric" error={fieldError('trial_days')} />
                </Show>
                <label class="ui-field inline">
                    <input type="checkbox" role="switch" class="ui-switch" name="immediate" data-ui="price-immediate" aria-describedby="price-immediate-help" />
                    <span class="ui-label">{t('web.studio.prices.immediate')}</span>
                </label>
                <p class="ui-help" id="price-immediate-help">
                    {t('web.studio.prices.immediate_help')}
                </p>
            </div>
        </FormDialog>
    );
}
