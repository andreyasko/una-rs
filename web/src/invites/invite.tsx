/**
 * "Invite friends" (`/invite`, the `invites.invite` form): the member's
 * layout form, and in its place, once sent, the link that was made with
 * Copy (`POST /invites` answers it this once), and whom it was mailed to.
 * Loaded by a page with the form (member/page.tsx).
 */
import { createSignal, flush, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { t } from '../app/i18n';
import { swap } from '../app/transition';
import { LayoutForm } from '../forms/form';
import { Copyable } from '../ui/copyable';

type Made = Schemas['CreatedInvite'];

export function InviteForm(props: { form: Schemas['Form']; heading?: string }): JSX.Element {
    const [made, setMade] = createSignal<Made | null>(null);
    let root: HTMLDivElement | undefined;
    /** What was pressed is gone: the field that took its place has the focus. */
    const show = async (next: Made | null, focus: string) => {
        await swap(() => setMade(() => next), 'same');
        flush();
        root?.querySelector<HTMLElement>(focus)?.focus();
    };
    return (
        <div ref={(el) => (root = el)}>
            <Show when={made()} fallback={<LayoutForm form={props.form} heading={props.heading} onSaved={(answer) => void show(answer as Made, '[data-ui="invite-link"]')} />}>
                {(m) => (
                    <section class="layout-form block" data-ui="invite-made">
                        <Show when={props.heading}>
                            <h1 class="layout-form-title">{props.heading}</h1>
                        </Show>
                        <p>{m().invite.email ? t('web.invites.mailed', { email: m().invite.email! }) : t('web.invites.made')}</p>
                        <Copyable url={m().link} label={t('web.invites.link')} ui="invite-link" />
                        <div class="actions start">
                            <button type="button" class="button" data-ui="invite-another" onClick={() => void show(null, 'input[name="email"]')}>
                                {t('web.invites.another')}
                            </button>
                        </div>
                    </section>
                )}
            </Show>
        </div>
    );
}
