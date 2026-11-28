/**
 * "N changes haven't been sent": asked before signing out or acting as another profile while the outbox holds
 * writes (docs/web-offline.md, "The outbox"). Either deletes them: signing out wipes the account's store, and
 * another profile's store is another owner's, which the core wipes. The dialog is the app's own (ui/dialog.tsx),
 * as every other question is, and Cancel is where focus starts. Loaded only when there is something to ask.
 */
import { createSignal, Show } from 'solid-js';
import { render } from '@solidjs/web';
import { t } from '../app/i18n';
import { Prompt } from '../ui/dialog';

/** Asks whether to go on; resolves true to go on, false to stay. */
export function askUnsent(count: number, what: 'sign_out' | 'switch'): Promise<boolean> {
    const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    return new Promise<boolean>((resolve) => {
        const host = document.createElement('div');
        document.body.append(host);
        const [open, setOpen] = createSignal(true);
        let answer = false;
        const close = (go: boolean) => {
            answer = go;
            setOpen(false);
        };
        const dispose = render(
            () => (
                <Show when={true}>
                    <Prompt
                        open={open()}
                        title={t('web.outbox.unsent_title', { count })}
                        description={t(what === 'sign_out' ? 'web.outbox.unsent_sign_out' : 'web.outbox.unsent_switch', { count })}
                        closeLabel={t('web.close')}
                        finalFocus={opener}
                        initialFocus='[data-ui="unsent-cancel"]'
                        onDismiss={(reason) => (reason === 'escape' || reason === 'close') && close(false)}
                        onSettled={(isOpen) => {
                            if (isOpen) return;
                            dispose();
                            host.remove();
                            resolve(answer);
                        }}
                    >
                        <div class="actions">
                            <button type="button" class="button" data-ui="unsent-cancel" onClick={() => close(false)}>
                                {t('web.cancel')}
                            </button>
                            <button type="button" class="button danger" data-ui="unsent-go" onClick={() => close(true)}>
                                {t(what === 'sign_out' ? 'web.outbox.unsent_sign_out_go' : 'web.outbox.unsent_switch_go')}
                            </button>
                        </div>
                    </Prompt>
                </Show>
            ),
            host,
        );
    });
}
