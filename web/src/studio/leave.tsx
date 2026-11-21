/**
 * The question before leaving unsaved changes (unsaved.ts): Stay, the
 * first and the default (Escape and the close icon too), or Leave, which
 * lets the held navigation go. Loaded only when it asks.
 */
import type { JSX } from '@solidjs/web';
import { Prompt } from '../ui/dialog';
import { t } from '../app/i18n';

export function LeaveDialog(props: { onLeave: () => void; onStay: () => void }): JSX.Element {
    return (
        <Prompt open title={t('web.studio.unsaved.title')} description={t('web.studio.unsaved.text')} closeLabel={t('web.close')} initialFocus="[data-ui=leave-stay]" onDismiss={() => props.onStay()}>
            <div class="actions" data-ui="leave">
                <button type="button" class="button primary" data-ui="leave-stay" onClick={() => props.onStay()}>
                    {t('web.studio.unsaved.stay')}
                </button>
                <button type="button" class="button danger" data-ui="leave-go" onClick={() => props.onLeave()}>
                    {t('web.studio.unsaved.leave')}
                </button>
            </div>
        </Prompt>
    );
}
