/**
 * A row's actions (docs/web-frame.md, "Row actions"): what una-rs says the
 * row offers the viewer (`actions` on each row of People, a profile's
 * connections, a group's members and the groups list), drawn as it says,
 * from the menu Studio composes (`profile_row`, `group_row`). Two at most
 * are buttons on the row; with three or more, the first is a button and the
 * rest are in a menu ("More actions for …", the APG menu button, loaded on
 * intent). An action this client doesn't know isn't drawn.
 *
 * A press shows its outcome at once (logic.ts, `step`), sends the write
 * through `send` (app/send.ts), and the answer settles it; a refusal puts
 * back what was shown and a toast says why. One press at a time on a row.
 * A button whose words change keeps focus; one that leaves the row hands
 * focus to the row's name. A row that leaves the list (Dismiss) leaves it
 * once una-rs has answered, the list taking it out (`onGone`) and focus
 * going to the next row's name, and a toast says so. Ending a friendship
 * asks first, as the profile's header does. A press from the menu says
 * what it did in a toast.
 *
 * Shared by the people lists (profiles/people-list.tsx) and the groups'
 * lists, which are lazy chunks themselves: so is this.
 */
import { createSignal, For, lazy, Loading, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { patient } from '../app/chunks';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { send } from '../app/send';
import { denied, suspended } from '../app/session';
import { OnIntent } from '../frame/intent';
import { offered, shown, split, step, type After, type RowAction } from './logic';
import './rows.css';

const Confirm = lazy(patient(() => import('../profiles/ask').then((m) => ({ default: m.Confirm }))));

const Dots = () => (
    <svg viewBox="0 0 24 24" width="16" height="16" fill="currentColor" aria-hidden="true">
        <circle cx="5" cy="12" r="1.6" />
        <circle cx="12" cy="12" r="1.6" />
        <circle cx="19" cy="12" r="1.6" />
    </svg>
);

const Cross = () => (
    <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M18 6 6 18" />
        <path d="m6 6 12 12" />
    </svg>
);

export function RowActions(props: {
    /** The row's profile or group. */
    id: string;
    name: string;
    actions: RowAction[] | undefined;
    layout?: 'row' | 'card' | 'sidebar';
    /** The row leaves the list (Dismiss). */
    onGone?: () => void;
    /** What an action settled at, and the answer, for what the list keeps of it (a group joined). */
    onSettled?: (action: string, after: After, answer: unknown) => void;
}): JSX.Element {
    const [all, setActions] = createSignal<RowAction[]>(props.actions ?? []);
    const may = () => ({ connect: !denied('graph.connect'), join: !suspended() });
    const actions = () => all().filter((a) => offered(a.action, a.state, may()));
    const [busy, setBusy] = createSignal(false);
    const [asking, setAsking] = createSignal<{ a: RowAction; opener: HTMLElement | null } | null>(null);
    let root: HTMLSpanElement | undefined;
    const isSidebar = () => props.layout === 'sidebar';
    const parts = () => {
        if (!isSidebar()) return split(actions(), props.id);
        const known = actions().filter((a) => step(a.action, a.state, props.id) !== null);
        const dismiss = known.find((a) => a.action === 'identity.dismiss') ?? null;
        const others = known.filter((a) => a.action !== 'identity.dismiss');
        return {
            inline: others.slice(0, 1),
            menu: others.slice(1),
            dismiss,
        };
    };

    /** `a` shown as `after`: in its new state, or taken off the row. */
    const put = (a: RowAction, after: After) =>
        setActions((all) => (after === null || after === 'gone' ? all.filter((x) => x.action !== a.action) : all.map((x) => (x.action === a.action ? shown(x, after) : x))));
    // The row's name: its first link a person can reach (a card's picture links too, kept out of the tab order).
    const NAME = 'a:not([tabindex="-1"]):not([aria-hidden="true"])';
    const nameLink = () => root?.closest('li')?.querySelector<HTMLElement>(NAME);
    /** The name of the row after this one, or before it: where focus goes when this one leaves. */
    const neighbour = () => {
        const li = root?.closest('li');
        return (li?.nextElementSibling ?? li?.previousElementSibling)?.querySelector<HTMLElement>(NAME) ?? null;
    };

    async function press(a: RowAction, fromMenu: boolean, asked = false) {
        const s = step(a.action, a.state, props.id);
        if (!s || busy()) return;
        if (s.ask && !asked) {
            setAsking({ a, opener: root?.querySelector<HTMLElement>(`[data-action="${CSS.escape(a.action)}"]`) ?? root?.querySelector<HTMLElement>('[data-ui="menu-trigger"]') ?? null });
            return;
        }
        const before = all();
        const focused = root?.contains(document.activeElement) ?? false;
        setBusy(true);
        // A row that leaves the list waits for the answer: it can't be put back where it was once gone.
        if (s.guess !== 'gone') put(a, s.guess);
        if (focused && (s.guess === null || !offered(a.action, s.guess, may()))) queueMicrotask(() => nameLink()?.focus());
        try {
            const answer = await send<unknown>(s.method, s.path, s.body);
            const after = s.settle(answer);
            props.onSettled?.(a.action, after, answer);
            if (after === 'gone') {
                if (focused) neighbour()?.focus();
                props.onGone?.();
                notify({ title: t('web.rows.dismissed', { name: props.name }), kind: 'success' });
                return;
            }
            if (after !== s.guess) {
                setActions(before);
                put(a, after);
            }
            if (fromMenu) notify({ title: after === null || !offered(a.action, after, may()) ? t('web.rows.done', { name: props.name }) : t(shown(a, after).named_key, { name: props.name }), kind: 'success' });
        } catch (e) {
            setActions(before);
            notify({ title: problemText(e), kind: 'error' });
        } finally {
            setBusy(false);
        }
    }

    const btnSize = () => (isSidebar() ? 'mini' : 'small');
    const dismissAction = () => {
        const p = parts();
        return 'dismiss' in p ? p.dismiss : null;
    };

    return (
        <span class="row-actions" data-ui="row-actions" data-layout={props.layout ?? undefined} ref={(el: HTMLSpanElement) => (root = el)}>
            {/* By name, so a button whose state changes is the same button and keeps focus. */}
            <For each={parts().inline.map((a) => a.action)}>
                {(name) => (
                    <Show when={actions().find((x) => x.action === name)}>
                        {(a) => (
                            <button
                                type="button"
                                class={`button ${btnSize()}${a().pressed ? '' : ' primary'}`}
                                data-ui="row-action"
                                data-action={a().action}
                                data-state={a().state}
                                aria-pressed={a().pressed === null ? undefined : a().pressed ? 'true' : 'false'}
                                aria-label={t(a().named_key, { name: props.name })}
                                aria-disabled={busy() ? 'true' : undefined}
                                onClick={() => void press(a(), false)}
                            >
                                {t(a().label_key)}
                            </button>
                        )}
                    </Show>
                )}
            </For>
            <Show when={dismissAction()}>
                {(d) => (
                    <button
                        type="button"
                        class="button ghost icon mini"
                        data-ui="row-action"
                        data-action={d().action}
                        data-state={d().state}
                        aria-label={t(d().named_key, { name: props.name })}
                        aria-disabled={busy() ? 'true' : undefined}
                        onClick={() => void press(d(), false)}
                    >
                        <Cross />
                    </button>
                )}
            </Show>
            <Show when={parts().menu.length}>
                <OnIntent
                    load={() => import('../ui/menu')}
                    arrows
                    button={(on) => (
                        <button type="button" class={`button ghost icon ${btnSize()}`} data-ui="menu-trigger" aria-haspopup="menu" aria-expanded="false" aria-label={t('web.rows.more', { name: props.name })} {...on}>
                            <Dots />
                        </button>
                    )}
                >
                    {(mod, focus) => (
                        <mod.Menu
                            trigger={<Dots />}
                            label={t('web.rows.more', { name: props.name })}
                            triggerClass={`button ghost icon ${btnSize()}`}
                            entries={parts().menu.map((a) => ({ kind: 'action' as const, value: a.action, label: t(a.label_key) }))}
                            onAction={(v) => {
                                const a = actions().find((x) => x.action === v);
                                if (a) void press(a, true);
                            }}
                            openOnMount={focus}
                            pendingLabel={t('web.pending')}
                        />
                    )}
                </OnIntent>
            </Show>
            <Show when={asking()}>
                {(q) => (
                    <Loading>
                        <Confirm
                            action="unfriend"
                            name={props.name}
                            opener={q().opener}
                            onAnswer={(yes) => {
                                const a = q().a;
                                setAsking(null);
                                if (yes) void press(a, false, true);
                            }}
                        />
                    </Loading>
                )}
            </Show>
        </span>
    );
}
