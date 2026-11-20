/**
 * `/ui`: the UI SDK check (docs/web-ui-sdk.md). A people search and an invite
 * dialog, built only from the wrappers in `ui/`. `a11y.mjs` drives this page.
 */
import { createSignal } from 'solid-js';
import { AsyncCombobox, type Option } from './ui/combobox';
import { Dialog, DialogButton } from './ui/dialog';
import { Choice } from './ui/radio';
import type { components } from '../../../../neo/packages/una-rs-client/src/schema';
import './ui/ui.css';

type Profile = components['schemas']['Profile'];

/** `GET /search/profiles`: names and handles. A newer query aborts the older request. */
async function searchPeople(q: string, signal: AbortSignal): Promise<Option[]> {
    const res = await fetch(`/api/v1/search/profiles?q=${encodeURIComponent(q)}`, { signal, credentials: 'same-origin', headers: { accept: 'application/json' } });
    if (!res.ok) throw new Error('http_' + res.status);
    const people: Profile[] = await res.json();
    return people.map((p) => ({ value: p.id, label: p.display_name, hint: p.handle ? '@' + p.handle : undefined }));
}

// In the app these come from the catalog; the spike has them in English.
const text = {
    loading: 'Searching…',
    failed: "Couldn't search.",
    count: (n: number) => (n === 1 ? '1 person' : `${n} people`),
    empty: (q: string) => `Nobody matches “${q}”.`,
    prompt: 'Type a name or handle.',
    show: 'Show people',
};

/** What the page did, for the test script to read. */
const log: { event: string; at: number; detail?: unknown }[] = [];
(window as any).__ui = log;
const note = (event: string, detail?: unknown) => log.push({ event, at: performance.now(), detail });

export function UiCheck() {
    const [person, setPerson] = createSignal<Option | null>(null);
    return (
        <main>
            <h1>UI check</h1>
            <p><a href="/" id="before">A link before the controls</a></p>
            <AsyncCombobox
                id="people"
                label="Person"
                placeholder="Type a name or handle"
                load={searchPeople}
                text={text}
                onChange={(o) => { setPerson(o); note('chosen', o?.value ?? null); }}
            />
            <p id="chosen">{person() ? `Chosen: ${person()!.label}` : 'Nobody chosen'}</p>
            <Dialog
                trigger="Invite…"
                title="Invite to the group"
                description="They get a notification and can accept or decline."
                closeLabel="Close"
                onOpenChange={(open, c) => note(open ? 'open' : 'close', c.value ? `${c.reason}:${c.value}` : c.reason)}
                onSettled={(open) => note(open ? 'opened' : 'closed')}
            >
                <label class="ui-field">
                    <span class="ui-label">Message</span>
                    <input class="ui-input" id="message" type="text" />
                </label>
                <Choice
                    label="Role"
                    name="role"
                    defaultValue="member"
                    options={[
                        { value: 'member', label: 'Member' },
                        { value: 'moderator', label: 'Moderator' },
                        { value: 'admin', label: 'Admin' },
                    ]}
                    onChange={(v) => note('role', v)}
                />
                <div class="ui-actions">
                    <DialogButton value="cancel">Cancel</DialogButton>
                    <DialogButton value="send" primary>Send</DialogButton>
                </div>
            </Dialog>
            <p><a href="/" id="after">A link after the controls</a></p>
        </main>
    );
}
