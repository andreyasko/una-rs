/**
 * An address to copy, in a field that selects itself, with a Copy button
 * that says when it did: a group's address and its invite link
 * (groups/dialogs.tsx), an invitation's link (invites/invite.tsx).
 */
import { createSignal, createUniqueId } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { wrote } from '../app/clipboard';
import { t } from '../app/i18n';
import './copyable.css';

export function Copyable(props: { url: string; label: string; ui: string }): JSX.Element {
    const id = createUniqueId();
    const [said, setSaid] = createSignal('');
    let field: HTMLInputElement | undefined;
    const copy = async () => {
        field?.select();
        // Not allowed here (no secure context, a browser's policy): the address is selected, to copy by hand.
        setSaid(t((await wrote(navigator.clipboard, props.url)) ? 'web.groups.copied' : 'web.groups.copy_by_hand'));
    };
    return (
        <div class="ui-field">
            <label class="ui-label" for={id}>
                {props.label}
            </label>
            <div class="copy-row">
                <input class="ui-input" id={id} data-ui={props.ui} readonly value={props.url} ref={(el) => (field = el)} onFocus={(e) => e.currentTarget.select()} />
                <button type="button" class="button" data-ui={`${props.ui}-copy`} onClick={() => void copy()}>
                    {t('web.groups.copy')}
                </button>
            </div>
            <p class="muted small" role="status" data-ui={`${props.ui}-said`}>
                {said()}
            </p>
        </div>
    );
}
