'use client';

import Link from 'next/link';
import { useState } from 'react';
import { LanguageName, LanguageProgress } from '@/components/language-progress';
import { LoadError } from '@/components/load-error';
import { Badge, Button, Card, Field, Input, Loading, Notice, PageHeader, Select, Switch, TextLink } from '@/components/ui';
import { answered, api, failureOf, problemOf } from '@/lib/api';
import { useConfirmed } from '@/lib/confirm';
import { useFocusOn } from '@/lib/focus';
import { moved } from '@/lib/key-rows';
import { DIRECTIONS, directionTitle, fieldProblem, languageProblem, nameProblem, type AdminLanguage, type Direction } from '@/lib/languages';
import { nameIssue, normalizeTag, ownName, wellFormedTag, writtenRightToLeft } from '@/lib/messages';
import { useLoad } from '@/lib/use-load';

type Outcome = { error?: unknown; response?: Response };

/** The id of one of a language's controls, for focus to go to it. */
const at = (language: { locale: string }, part: 'link' | 'serve' | 'up' | 'down' | 'edit' | 'default' | 'delete') => `lang-${language.locale}-${part}`;
const ADD = 'lang-add';

/**
 * The site's languages, as UNA's Studio → Polyglot → Languages: each with its
 * own name, direction, whether the site serves it and how much of the site it
 * words. A row leads to the language's messages.
 */
export default function LanguagesPage() {
    const confirmed = useConfirmed();
    const focusOn = useFocusOn();
    const { data, error, loading, reload, setData } = useLoad(() => answered(api.GET('/api/v1/admin/i18n/languages')));
    const [adding, setAdding] = useState(false);
    const [editing, setEditing] = useState<string | null>(null);
    const [failed, setFailed] = useState<unknown>(null);
    const [added, setAdded] = useState<AdminLanguage | null>(null);
    const [busy, setBusy] = useState(false);

    const languages = data?.languages ?? [];
    const served = languages.filter((l) => l.enabled).length;
    // The site's own come first; a built-in language it hasn't taken is listed after them and has no place to move to.
    const placed = languages.filter((l) => l.taken).length;

    /**
     * Runs a change and shows its refusal above the list. The list is read
     * again afterwards, unless `applied` put the change's own answer in its
     * place. Whatever happens, the buttons come back.
     */
    const run = async <T extends Outcome>(change: () => Promise<T>, applied?: (result: T) => boolean): Promise<boolean> => {
        setBusy(true);
        setFailed(null);
        setAdded(null);
        let ok = false;
        let reread = true;
        try {
            const result = await confirmed(change);
            const failure = failureOf(result);
            if (failure) setFailed(failure);
            else {
                ok = true;
                reread = !applied?.(result);
            }
        } catch (e) {
            setFailed(e);
        } finally {
            try {
                if (reread) await reload();
            } finally {
                setBusy(false);
            }
        }
        return ok;
    };

    const patch = (locale: string, body: { enabled: boolean }) => api.PATCH('/api/v1/admin/i18n/languages/{locale}', { params: { path: { locale } }, body });

    const move = (from: number, to: number) => {
        const order = moved(languages, from, to);
        const language = languages[from];
        if (!data || !order || !language) return;
        // Shown at once; the server's answer, the list in its new order, replaces it.
        setData({ ...data, languages: order });
        void run(
            () => api.PUT('/api/v1/admin/i18n/languages/order', { body: { locales: order.map((l) => l.locale) } }),
            (result) => {
                if (!result.data) return false;
                setData(result.data);
                return true;
            },
        ).then(() => {
            // The arrow that was pressed, or at an end of the list the other one.
            if (to < from) focusOn(at(language, 'up'), at(language, 'down'));
            else focusOn(at(language, 'down'), at(language, 'up'));
        });
    };

    const serve = (language: AdminLanguage, enabled: boolean) => void run(() => patch(language.locale, { enabled })).then(() => focusOn(at(language, 'serve'), at(language, 'link')));

    const makeDefault = (language: AdminLanguage) =>
        void run(async (): Promise<Outcome> => {
            // Saving a settings group replaces all of it, so the rest is sent back as it was just read.
            const settings = await api.GET('/api/v1/admin/settings');
            const unread = failureOf(settings);
            if (unread) return { error: unread };
            const site = settings.data?.find((group) => group.key === 'site')?.value;
            // Never a write of settings that weren't read: it would put the site's name and the rest back to their defaults.
            if (!site || typeof site !== 'object' || Array.isArray(site)) {
                return { error: { title: 'Studio couldn’t read the site’s settings, so the default language is as it was. Try again.' } };
            }
            return api.PUT('/api/v1/admin/settings/{key}', { params: { path: { key: 'site' } }, body: { ...site, default_locale: language.locale } });
        }).then(() => focusOn(at(language, 'default'), at(language, 'link')));

    const remove = (language: AdminLanguage, index: number) => {
        const sure = window.confirm(
            `Delete ${language.title} (${language.locale})? Everything written for it goes too: its wording of the site’s messages, its own keys and its labels of profile fields. Members who chose it will see the site in the default language. This can’t be undone.`,
        );
        if (!sure) return;
        // Once its row is gone, the row that takes its place.
        const next = languages[index + 1] ?? languages[index - 1];
        void run(() => api.DELETE('/api/v1/admin/i18n/languages/{locale}', { params: { path: { locale: language.locale } } })).then((ok) => {
            if (ok) focusOn(next ? at(next, 'link') : ADD, ADD);
            else focusOn(at(language, 'delete'), at(language, 'link'));
        });
    };

    const configured = data ? languages.find((l) => l.locale === data.configured_default) : undefined;
    const inUse = data ? languages.find((l) => l.locale === data.default) : undefined;

    return (
        <>
            <PageHeader
                title="Languages"
                description="The languages the site is offered in. Add one, write its wording, then serve it: visitors and members choose among the languages that are served. A built-in language comes with its wording and is off until you serve it."
                actions={!adding && <Button id={ADD} tone="primary" onClick={() => setAdding(true)}>Add language</Button>}
            />
            {adding && (
                <AddLanguage
                    onCancel={() => {
                        setAdding(false);
                        focusOn(ADD);
                    }}
                    onAdded={(language) => {
                        setAdding(false);
                        setFailed(null);
                        setAdded(language);
                        void reload().then(() => focusOn(at(language, 'link'), ADD));
                    }}
                />
            )}
            <div className="space-y-4">
                {data && data.configured_default !== data.default ? (
                    <Notice>
                        The settings name {configured ? <LanguageName language={configured} /> : null}
                        {configured ? ` (${configured.locale})` : `“${data.configured_default}”`} as the default language, but the site doesn’t serve it, so it uses{' '}
                        {inUse ? <LanguageName language={inUse} /> : data.default} instead. Serve {configured ? <LanguageName language={configured} /> : 'it'}, or make another language the
                        default.
                    </Notice>
                ) : null}
                {failed ? <Notice tone="error">{fieldProblem(failed, 'default_locale') ?? languageProblem(failed)}</Notice> : null}
                {added ? (
                    <Notice tone="ok">
                        <LanguageName language={added} /> is added{added.enabled ? ' and served' : ''}.{' '}
                        <TextLink href={`/languages/${encodeURIComponent(added.locale)}`}>Write its wording</TextLink>
                        {added.enabled ? '.' : ', then switch it on.'}
                    </Notice>
                ) : null}
                {error ? (
                    <div className="space-y-3">
                        <LoadError error={error instanceof TypeError ? { title: languageProblem(error) } : error} />
                        <Button disabled={loading} onClick={() => void reload()}>Try again</Button>
                    </div>
                ) : loading && !data ? (
                    <Loading />
                ) : (
                    <div className="overflow-x-auto rounded-lg border border-line bg-panel">
                        <table className="w-full text-sm">
                            <thead>
                                <tr className="border-b border-line text-left text-xs text-muted">
                                    <th scope="col" className="px-3 py-2 font-medium">Language</th>
                                    <th scope="col" className="px-3 py-2 font-medium">Written</th>
                                    <th scope="col" className="px-3 py-2 font-medium">Wording</th>
                                    <th scope="col" className="px-3 py-2 font-medium">Served</th>
                                    <th scope="col" className="px-2 py-2 font-medium"><span className="sr-only">Actions</span></th>
                                </tr>
                            </thead>
                            <tbody className="divide-y divide-line">
                                {languages.map((language, i) => {
                                    const href = `/languages/${encodeURIComponent(language.locale)}`;
                                    // The default is always served, and a site always serves a language.
                                    const mustServe = language.enabled && (language.default || served <= 1);
                                    const whyServed = `lang-${language.locale}-why-served`;
                                    const whyNotDefault = `lang-${language.locale}-why-not-default`;
                                    return editing === language.locale ? (
                                        <tr key={language.locale}>
                                            <td colSpan={5} className="px-3 py-3">
                                                <EditLanguage
                                                    language={language}
                                                    onCancel={() => {
                                                        setEditing(null);
                                                        focusOn(at(language, 'edit'));
                                                    }}
                                                    onSaved={() => {
                                                        setEditing(null);
                                                        void reload().then(() => focusOn(at(language, 'edit')));
                                                    }}
                                                />
                                            </td>
                                        </tr>
                                    ) : (
                                        <tr key={language.locale} className="align-top">
                                            <th scope="row" className="px-3 py-2.5 text-left font-normal">
                                                <Link
                                                    id={at(language, 'link')}
                                                    href={href}
                                                    lang={language.locale}
                                                    className="font-medium text-link underline decoration-link/40 underline-offset-2 hover:decoration-link focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
                                                >
                                                    <bdi>{language.title}</bdi>
                                                </Link>
                                                <div className="mt-0.5 flex flex-wrap items-center gap-1.5">
                                                    <span className="font-mono text-xs text-muted">{language.locale}</span>
                                                    {language.default && <Badge>Default</Badge>}
                                                    {language.builtin && <Badge>Built in</Badge>}
                                                    {!language.enabled && <Badge>Not served</Badge>}
                                                </div>
                                            </th>
                                            <td className="px-3 py-2.5 whitespace-nowrap">{directionTitle(language.direction)}</td>
                                            <td className="px-3 py-2.5">
                                                <LanguageProgress title={language.title} translated={language.translated} total={language.total} className="min-w-44" />
                                            </td>
                                            <td className="px-3 py-2.5">
                                                <Switch
                                                    id={at(language, 'serve')}
                                                    label={`Serve ${language.title}`}
                                                    describedBy={mustServe ? whyServed : undefined}
                                                    checked={language.enabled}
                                                    disabled={busy || mustServe}
                                                    onChange={(enabled) => serve(language, enabled)}
                                                />
                                                {mustServe && (
                                                    <p id={whyServed} className="mt-1 max-w-40 text-xs text-muted text-pretty">
                                                        {language.default ? 'The default language is always served.' : 'A site always serves a language.'}
                                                    </p>
                                                )}
                                            </td>
                                            <td className="px-2 py-2.5">
                                                <div className="flex flex-wrap justify-end gap-1">
                                                    <Button id={at(language, 'up')} size="mini" disabled={busy || i === 0 || !language.taken} onClick={() => move(i, i - 1)} aria-label={`Move ${language.title} up`}>↑</Button>
                                                    <Button id={at(language, 'down')} size="mini" disabled={busy || i >= placed - 1 || !language.taken} onClick={() => move(i, i + 1)} aria-label={`Move ${language.title} down`}>↓</Button>
                                                    <Button id={at(language, 'edit')} size="mini" disabled={busy} onClick={() => setEditing(language.locale)} aria-label={`Edit ${language.title}`}>Edit</Button>
                                                    {!language.default && (
                                                        <Button
                                                            id={at(language, 'default')}
                                                            size="mini"
                                                            disabled={busy || !language.enabled}
                                                            onClick={() => makeDefault(language)}
                                                            aria-label={`Make ${language.title} the default`}
                                                            aria-describedby={language.enabled ? undefined : whyNotDefault}
                                                        >
                                                            Make default
                                                        </Button>
                                                    )}
                                                    {!language.default && !language.builtin && (
                                                        <Button id={at(language, 'delete')} size="mini" tone="danger" disabled={busy} onClick={() => remove(language, i)} aria-label={`Delete ${language.title}`}>Delete</Button>
                                                    )}
                                                </div>
                                                {!language.default && !language.enabled && (
                                                    <p id={whyNotDefault} className="mt-1 text-right text-xs text-muted">
                                                        Serve it to make it the default.
                                                    </p>
                                                )}
                                            </td>
                                        </tr>
                                    );
                                })}
                            </tbody>
                        </table>
                    </div>
                )}
            </div>
        </>
    );
}

function AddLanguage({ onAdded, onCancel }: { onAdded: (language: AdminLanguage) => void; onCancel: () => void }) {
    const confirmed = useConfirmed();
    const [tag, setTag] = useState('');
    // Until they're typed or chosen, the name and direction follow the tag.
    const [typedName, setTypedName] = useState<string | null>(null);
    const [chosenDirection, setChosenDirection] = useState<Direction | null>(null);
    const [enabled, setEnabled] = useState(false);
    const [failed, setFailed] = useState<unknown>(null);
    const [busy, setBusy] = useState(false);

    const locale = normalizeTag(tag);
    const shaped = wellFormedTag(locale);
    const name = typedName ?? ownName(locale) ?? '';
    const direction = chosenDirection ?? (writtenRightToLeft(locale) ? 'rtl' : 'ltr');
    // A name may be left empty; one that is written has to be one una-rs takes.
    const issue = name.trim() === '' ? null : nameIssue(name);

    const add = async (event: React.FormEvent) => {
        event.preventDefault();
        if (!shaped || issue) return;
        setBusy(true);
        setFailed(null);
        try {
            const result = await confirmed(() =>
                // Without a name una-rs takes the one it knows the language by, else the tag.
                api.POST('/api/v1/admin/i18n/languages', { body: { locale, title: name.trim() || undefined, direction, enabled } }),
            );
            const failure = failureOf(result);
            if (failure) setFailed(failure);
            else if (result.data) onAdded(result.data);
            else setFailed({ title: 'The server didn’t say what it added. Look at the list before adding it again.' });
        } catch (e) {
            setFailed(e);
        } finally {
            setBusy(false);
        }
    };

    // Refusals show where they were made: about the tag under it, about the name under that.
    const refusedTag = fieldProblem(failed, 'locale') ?? (problemOf(failed)?.code === 'language_exists' ? languageProblem(failed) : undefined);
    const tagError = refusedTag ?? (tag !== '' && !shaped ? 'A tag is two or three letters, then optional parts after hyphens: fr, pt-br, zh-hant.' : undefined);
    const nameError = nameProblem(issue, failed);
    const other = failed && !refusedTag && !fieldProblem(failed, 'title') ? languageProblem(failed) : null;

    return (
        <Card className="mb-4">
            <form onSubmit={(e) => void add(e)} className="grid gap-4 sm:grid-cols-3">
                <Field label="Language tag" hint="Its code, such as fr, pt-br or zh-hant." error={tagError}>
                    <Input
                        value={tag}
                        required
                        autoFocus
                        maxLength={40}
                        autoCapitalize="none"
                        autoCorrect="off"
                        spellCheck={false}
                        className="font-mono"
                        onChange={(e) => {
                            setFailed(null);
                            setTag(e.target.value.toLowerCase().replace(/_/g, '-').replace(/\s+/g, ''));
                        }}
                    />
                </Field>
                <Field label="Name" hint="As its speakers write it. Left empty, the server uses its own name for the language, or the tag if it knows none." error={nameError}>
                    <Input value={name} maxLength={120} lang={shaped ? locale : undefined} dir="auto" onChange={(e) => setTypedName(e.target.value)} />
                </Field>
                <Field label="Written">
                    <Select value={direction} onChange={(e) => setChosenDirection(e.target.value as Direction)}>
                        {DIRECTIONS.map((d) => (
                            <option key={d.id} value={d.id}>{d.title}</option>
                        ))}
                    </Select>
                </Field>
                <div className="flex items-start gap-3 sm:col-span-3">
                    <Switch id="lang-new-serve" labelledBy="lang-new-serve-label" describedBy="lang-new-serve-hint" checked={enabled} onChange={setEnabled} />
                    <div className="text-sm">
                        <label id="lang-new-serve-label" htmlFor="lang-new-serve">Serve it now</label>
                        <p id="lang-new-serve-hint" className="text-xs text-muted text-pretty">
                            Off, nobody is offered the language while you write its wording. On, it’s offered at once, with English where it has no words yet.
                        </p>
                    </div>
                </div>
                {other ? <div className="sm:col-span-3"><Notice tone="error">{other}</Notice></div> : null}
                <div className="flex gap-2 sm:col-span-3">
                    <Button type="submit" tone="primary" disabled={busy || !shaped || !!issue}>Add language</Button>
                    <Button type="button" onClick={onCancel}>Cancel</Button>
                </div>
            </form>
        </Card>
    );
}

function EditLanguage({ language, onSaved, onCancel }: { language: AdminLanguage; onSaved: () => void; onCancel: () => void }) {
    const confirmed = useConfirmed();
    const [title, setTitle] = useState(language.title);
    const [direction, setDirection] = useState<Direction>(language.direction);
    const [failed, setFailed] = useState<unknown>(null);
    const [busy, setBusy] = useState(false);
    const changed = title.trim() !== language.title || direction !== language.direction;
    const issue = nameIssue(title);

    const save = async (event: React.FormEvent) => {
        event.preventDefault();
        if (issue) return;
        setBusy(true);
        setFailed(null);
        try {
            const result = await confirmed(() =>
                api.PATCH('/api/v1/admin/i18n/languages/{locale}', {
                    params: { path: { locale: language.locale } },
                    body: {
                        title: title.trim() !== language.title ? title.trim() : undefined,
                        direction: direction !== language.direction ? direction : undefined,
                    },
                }),
            );
            const failure = failureOf(result);
            if (failure) setFailed(failure);
            else onSaved();
        } catch (e) {
            setFailed(e);
        } finally {
            setBusy(false);
        }
    };

    const titleError = nameProblem(title === '' ? null : issue, failed);

    return (
        <form onSubmit={(e) => void save(e)} className="flex flex-wrap items-start gap-3">
            <div className="w-64">
                <Field label={`Name of ${language.locale}`} hint="As its speakers write it." error={titleError}>
                    <Input value={title} required maxLength={120} lang={language.locale} dir="auto" autoFocus onChange={(e) => setTitle(e.target.value)} />
                </Field>
            </div>
            <div className="w-44">
                <Field label="Written">
                    <Select value={direction} onChange={(e) => setDirection(e.target.value as Direction)}>
                        {DIRECTIONS.map((d) => (
                            <option key={d.id} value={d.id}>{d.title}</option>
                        ))}
                    </Select>
                </Field>
            </div>
            <div className="flex gap-2 pt-[1.5625rem]">
                <Button type="submit" tone="primary" disabled={busy || !changed || !!issue}>Save</Button>
                <Button type="button" onClick={onCancel}>Cancel</Button>
            </div>
            {failed && !fieldProblem(failed, 'title') ? <p role="alert" className="w-full text-xs italic text-danger">{languageProblem(failed)}</p> : null}
        </form>
    );
}
