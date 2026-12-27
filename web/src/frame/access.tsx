/**
 * The Accessibility switches where una-rs lets a person choose the theme outside a menu (Studio's Display popover and
 * Settings → Account): the same three as the footer's and the account menu's (frame/access-rows.ts).
 */
import { For } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { Glyph } from '../ui/glyphs';
import { ACCESS_ROWS } from './access-rows';

export function AccessChoices(): JSX.Element {
    return (
        <div class="access" role="group" aria-label={t('web.display.accessibility')} data-ui="access">
            <For each={ACCESS_ROWS}>
                {(row) => (
                    <label class="access-switch-row">
                        <span class="access-switch-label">
                            <Glyph name={row.icon} />
                            <span>{t(row.key)}</span>
                        </span>
                        <input type="checkbox" role="switch" class="ui-switch" data-ui={`access-${row.name}`} checked={row.on()} onChange={(e) => row.turn(e.currentTarget.checked)} />
                    </label>
                )}
            </For>
        </div>
    );
}
