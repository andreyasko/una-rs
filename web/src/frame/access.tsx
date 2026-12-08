/**
 * The Accessibility choices, where una-rs lets a person choose the theme (the Display popover and
 * Settings → Account), as UNA's footer popup and NEO's Preferences: Increase contrast, Reduce motion,
 * and Compact mode.
 */
import { For } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { contrast, motion, setContrast, setMotion, type Contrast, type Motion } from '../app/access';
import { t } from '../app/i18n';
import { density, setDensity } from '../app/theme';

const CONTRASTS: [Contrast, string][] = [['system', 'web.display.system'], ['more', 'web.display.on'], ['less', 'web.display.off']];
const MOTIONS: [Motion, string][] = [['system', 'web.display.system'], ['reduce', 'web.display.on']];

const Rows3Icon = () => (
    <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <rect width="18" height="18" x="3" y="3" rx="2" />
        <path d="M21 9H3" />
        <path d="M21 15H3" />
    </svg>
);

/** `name` keeps the radio groups apart when the popover and the settings page are both open. */
export function AccessChoices(props: { name: string }): JSX.Element {
    return (
        <div class="access" role="group" aria-label={t('web.display.accessibility')} data-ui="access">
            <fieldset class="choices">
                <legend>{t('web.display.contrast')}</legend>
                <For each={CONTRASTS}>
                    {([value, key]) => (
                        <label class="choice">
                            <input type="radio" name={`${props.name}-contrast`} value={value} data-ui="contrast" checked={contrast() === value} onChange={() => setContrast(value)} />
                            {t(key)}
                        </label>
                    )}
                </For>
            </fieldset>
            <fieldset class="choices">
                <legend>{t('web.display.motion')}</legend>
                <For each={MOTIONS}>
                    {([value, key]) => (
                        <label class="choice">
                            <input type="radio" name={`${props.name}-motion`} value={value} data-ui="motion" checked={motion() === value} onChange={() => setMotion(value)} />
                            {t(key)}
                        </label>
                    )}
                </For>
            </fieldset>
            <label class="access-switch-row">
                <span class="access-switch-label">
                    <Rows3Icon />
                    <span>{t('web.display.compact_mode')}</span>
                </span>
                <input
                    type="checkbox"
                    role="switch"
                    class="ui-switch"
                    data-ui="density-compact"
                    checked={density() === 'compact'}
                    onChange={(e) => setDensity(e.currentTarget.checked ? 'compact' : 'standard')}
                />
            </label>
        </div>
    );
}
