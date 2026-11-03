'use client';

import { useEffect, useState } from 'react';
import { api, fieldErrors, summarize, type Schema } from '@/lib/api';
import { useConfirmed } from '@/lib/confirm';
import { SchemaForm, type JsonSchema } from './schema-form';
import { Button, Card, Notice } from './ui';

type Group = Schema<'SettingsGroupInfo'>;
type Value = Record<string, unknown>;

/** A form for one settings group, generated from its JSON Schema. */
export function SettingsEditor({ group, onSaved }: { group: Group; onSaved: (group: Group) => void }) {
    const confirmed = useConfirmed();
    const [value, setValue] = useState<Value>((group.value ?? {}) as Value);
    const [saveError, setSaveError] = useState<unknown>(null);
    const [saved, setSaved] = useState(false);
    const [busy, setBusy] = useState(false);

    useEffect(() => {
        setValue((group.value ?? {}) as Value);
    }, [group]);

    const save = async (event: React.FormEvent) => {
        event.preventDefault();
        setBusy(true);
        setSaved(false);
        setSaveError(null);
        const result = await confirmed(() =>
            api.PUT('/api/v1/admin/settings/{key}', { params: { path: { key: group.key } }, body: value }),
        );
        setBusy(false);
        if (result.error) {
            setSaveError(result.error);
            return;
        }
        if (result.data) onSaved(result.data);
        setSaved(true);
    };

    const changed = JSON.stringify(group.value) !== JSON.stringify(value);

    return (
        <Card>
            <form onSubmit={save} className="space-y-5">
                <SchemaForm schema={(group.schema ?? {}) as JsonSchema} value={value} onChange={setValue} errors={fieldErrors(saveError)} />
                {saveError ? <Notice tone="error">{summarize(saveError)}</Notice> : null}
                {saved && !changed && <Notice tone="ok">Saved.</Notice>}
                <div className="flex gap-2">
                    <Button type="submit" tone="primary" disabled={busy || !changed}>Save</Button>
                    <Button type="button" disabled={busy || !changed} onClick={() => setValue((group.value ?? {}) as Value)}>Undo changes</Button>
                </div>
            </form>
        </Card>
    );
}
