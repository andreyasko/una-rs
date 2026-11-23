/**
 * The question a profile's header asks before a press the other person
 * shares in: blocking them, or ending a friendship. The dialog wrapper's
 * `Prompt`: Escape, the close icon and Cancel give up, and focus goes back
 * to the menu's button. Loaded when first asked.
 */
import { createSignal } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { Prompt } from '../ui/dialog';
import type { Action } from './logic';

export function Confirm(props: { action: Action; name: string; opener: HTMLElement | null; onAnswer: (yes: boolean) => void }): JSX.Element {
    const [open, setOpen] = createSignal(true);
    let yes = false;
    const close = (answer: boolean) => {
        yes = answer;
        setOpen(false);
    };
    return (
        <Prompt
            open={open()}
            title={t(`web.profile.ask.${props.action}`, { name: props.name })}
            description={t(`web.profile.ask.${props.action}.text`)}
            closeLabel={t('web.close')}
            initialFocus='[data-ui="profile-ask-cancel"]'
            finalFocus={props.opener}
            onDismiss={() => close(false)}
            onSettled={(isOpen) => isOpen || props.onAnswer(yes)}
        >
            <div class="actions" data-ui="profile-ask" data-action={props.action}>
                <button type="button" class="button" data-ui="profile-ask-cancel" onClick={() => close(false)}>
                    {t('web.cancel')}
                </button>
                <button type="button" class="button danger" data-ui="profile-ask-confirm" onClick={() => close(true)}>
                    {t(`web.profile.${props.action}`)}
                </button>
            </div>
        </Prompt>
    );
}
