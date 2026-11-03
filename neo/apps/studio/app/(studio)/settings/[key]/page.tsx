'use client';

import { useParams } from 'next/navigation';
import { useEffect, useState } from 'react';
import { LoadError } from '@/components/load-error';
import { SchemaForm, type JsonSchema } from '@/components/schema-form';
import { Button, Card, Loading, Notice, PageHeader, TextLink } from '@/components/ui';
import { api, fieldErrors, summarize } from '@/lib/api';
import { useConfirmed } from '@/lib/confirm';
import { useLoad } from '@/lib/use-load';

type Value = Record<string, unknown>;

export default function SettingsGroup() {
    const { key } = useParams<{ key: string }>();
    const confirmed = useConfirmed();
    const { data, error, loading, setData } = useLoad(() => api.GET('/api/v1/admin/settings'));
    const group = data?.find((g) => g.key === key);
    const [value, setValue] = useState<Value>({});
    const [saveError, setSaveError] = useState<unknown>(null);
    const [saved, setSaved] = useState(false);
    const [busy, setBusy] = useState(false);

    useEffect(() => {
        if (group) setValue((group.value ?? {}) as Value);
    }, [group]);

    const save = async (event: React.FormEvent) => {
        event.preventDefault();
        setBusy(true);
        setSaved(false);
        setSaveError(null);
        const result = await confirmed(() =>
            api.PUT('/api/v1/admin/settings/{key}', { params: { path: { key } }, body: value }),
        );
        setBusy(false);
        if (result.error) {
            setSaveError(result.error);
            return;
        }
        if (result.data) setData(data?.map((g) => (g.key === key ? result.data! : g)));
        setSaved(true);
    };

    const changed = group && JSON.stringify(group.value) !== JSON.stringify(value);

    return (
        <>
            <PageHeader title={key} description="Values that aren’t set use the module’s defaults." actions={<TextLink href="/settings">All settings</TextLink>} />
            {error ? (
                <LoadError error={error} />
            ) : loading && !data ? (
                <Loading />
            ) : !group ? (
                <Notice tone="error">There’s no settings group called {key}.</Notice>
            ) : (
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
            )}
        </>
    );
}
