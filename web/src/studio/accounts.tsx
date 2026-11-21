/**
 * Studio > Accounts, skeleton: find a person (`GET /search/profiles`) with
 * the async combobox. What to do with them comes with the area's screens.
 */
import { createSignal, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { AsyncCombobox, type Option } from '../ui/combobox';
import { get, type Profile } from '../app/api';
import { t } from '../app/i18n';
import { Placeholder } from './studio';

async function people(q: string, signal: AbortSignal): Promise<Option[]> {
    const found = await get<Profile[]>(`/search/profiles?q=${encodeURIComponent(q)}`, signal);
    return found.map((p) => ({ value: p.id, label: p.display_name, hint: p.handle ? '@' + p.handle : undefined }));
}

export function Accounts(props: { api: string[] }): JSX.Element {
    const [chosen, setChosen] = createSignal<Option | null>(null);
    return (
        <>
            <section class="card">
                <AsyncCombobox
                    label={t('web.studio.accounts.find')}
                    placeholder={t('web.studio.accounts.placeholder')}
                    load={people}
                    onChange={setChosen}
                    text={{
                        loading: t('web.search.loading'),
                        failed: t('web.search.failed'),
                        count: (n) => t('web.search.people', { count: n }),
                        empty: (query) => t('web.search.empty', { query }),
                        prompt: t('web.search.prompt'),
                        show: t('web.search.show'),
                    }}
                />
                <Show when={chosen()}>{(o) => <p class="muted">{t('web.studio.accounts.chosen', { name: o().label })}</p>}</Show>
            </section>
            <Placeholder api={props.api} />
        </>
    );
}
