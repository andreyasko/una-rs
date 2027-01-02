/**
 * The composer's editor: a `contenteditable` with the handful of marks
 * una-rs's sanitizer keeps (bold, italic, strikethrough, lists, a quote, a
 * link), and nothing more. docs/web-member-compose.md says why it isn't
 * ProseMirror yet, and what would change that.
 *
 * - **Out**: `value()` writes the content out with compose/rich.ts, which
 *   walks the nodes and emits only allowlisted tags with their text escaped.
 * - **In**: an existing post's `body_html` (the API's, sanitized there) or a
 *   kept draft is parsed into a document that runs nothing (`DOMParser`),
 *   written out by the same walk, and copied into the editor node by node
 *   (`fill`): the editor never sets a string as markup.
 * - **Paste and drop** are taken as plain text (`insertText`), so markup
 *   from another page never reaches the editor; files among them are handed
 *   to the composer as attachments.
 * - The marks are the browser's editing commands (`execCommand`): old, and
 *   in every browser. What they leave (`<b>`, `<div>`, `<span style>`) is
 *   normalized on the way out, so nothing depends on their markup.
 *
 * It is a labelled multi-line textbox; the toolbar's buttons are toggles
 * (`aria-pressed`) in the tab order before it, and Ctrl/⌘+B and +I work as
 * everywhere. While a `@handle` is being typed, people who match are offered
 * under it (`GET /search/profiles`, or the caller's `people`: the messenger
 * offers a conversation's members), chosen with the arrows and Enter; una-rs
 * reads mentions and `#tags` from the text itself.
 *
 * `compact` keeps the toolbar behind a button (the messenger's one line);
 * `onKey` sees each key first (Enter sends a message there) and says
 * whether it took it.
 */
import { createSignal, For, Show, onCleanup } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Profile } from '../app/api';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { mentionAt, safeHref, serialize, WRITES } from './rich';

export type EditorHandle = {
    /** The content as `body_html`. */
    value: () => string;
    set: (html: string) => void;
    focus: () => void;
};

type Command = { name: string; label: string; command: string; argument?: string; icon: string };
// Each mark's Lucide icon (ISC, https://lucide.dev/license), drawn as the button's size says (src/ui/controls.css).
const COMMANDS: Command[] = [
    { name: 'bold', label: 'web.editor.bold', command: 'bold', icon: '<path d="M6 12h9a4 4 0 0 1 0 8H7a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1h7a4 4 0 0 1 0 8"/>' },
    { name: 'italic', label: 'web.editor.italic', command: 'italic', icon: '<path d="M19 4h-9M14 20H5M15 4 9 20"/>' },
    { name: 'strike', label: 'web.editor.strike', command: 'strikeThrough', icon: '<path d="M16 4H9a3 3 0 0 0-2.83 4M14 12a4 4 0 0 1 0 8H6M4 12h16"/>' },
    { name: 'bullets', label: 'web.editor.bullets', command: 'insertUnorderedList', icon: '<path d="M3 5h.01M3 12h.01M3 19h.01M8 5h13M8 12h13M8 19h13"/>' },
    { name: 'numbers', label: 'web.editor.numbers', command: 'insertOrderedList', icon: '<path d="M11 5h10M11 12h10M11 19h10M4 4h1v5M4 9h2M6.5 20H3.4c0-1 2.6-1.925 2.6-3.5a1.5 1.5 0 0 0-2.6-1.02"/>' },
    { name: 'quote', label: 'web.editor.quote', command: 'formatBlock', argument: 'blockquote', icon: '<path d="M17 5H3M21 12H8M21 19H8M3 12v7"/>' },
];
const LINK = '<path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"/><path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/>';
/** The toolbar's toggle in the messenger: Lucide's baseline, an underlined A. */
const MARKS = '<path d="M4 20h16M6 16l6-12 6 12M8 12h8"/>';
const glyph = (inner: string) => <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" innerHTML={inner} />;

const inert = (html: string) => new DOMParser().parseFromString(`<!doctype html><body>${html}`, 'text/html').body;

/** Copies `from`'s nodes into `into`, element by element: only the tags the editor writes, a link's checked `href`, and text. */
function copy(from: Node, into: Node) {
    for (const node of Array.from(from.childNodes)) {
        if (node.nodeType === 3) into.appendChild(document.createTextNode(node.nodeValue ?? ''));
        else if (node instanceof Element) {
            const tag = node.tagName.toLowerCase();
            if (!(WRITES as readonly string[]).includes(tag)) continue;
            const made = document.createElement(tag);
            const href = tag === 'a' ? safeHref(node.getAttribute('href')) : null;
            if (href) made.setAttribute('href', href);
            copy(node, made);
            into.appendChild(made);
        }
    }
}

/**
 * Puts `html` (a post's `body_html`, or a kept draft) in the editor: parsed into a document where nothing runs,
 * written out by the allowlist's walk, parsed again and copied in node by node. No string is ever set as markup.
 */
function fill(into: HTMLElement, html: string) {
    into.textContent = '';
    if (html) copy(inert(serialize(inert(html))), into);
}

let made = 0;

export function Editor(props: {
    label: string;
    placeholder?: string;
    initial?: string;
    invalid?: boolean;
    describedBy?: string;
    handle: (handle: EditorHandle) => void;
    onInput: () => void;
    onFiles?: (files: File[]) => void;
    /** Ctrl/⌘+Enter. */
    onSubmit?: () => void;
    /** Who `@` offers for what is typed after it; `/search/profiles` when left out. */
    people?: (query: string) => Promise<Profile[]>;
    /** The marks behind a button, shown when it is pressed. */
    compact?: boolean;
    /** Sees a key before the editor does, but while people are offered; true when it took it. */
    onKey?: (e: KeyboardEvent) => boolean;
}): JSX.Element {
    const id = `editor-${++made}`;
    let box: HTMLDivElement | undefined;
    const [active, setActive] = createSignal<Record<string, boolean>>({});
    const [linking, setLinking] = createSignal(false);
    const [linkError, setLinkError] = createSignal(false);
    const [toolsShown, setToolsShown] = createSignal(!props.compact);
    const [empty, setEmpty] = createSignal(true);
    const [people, setPeople] = createSignal<Profile[]>([]);
    const [chosen, setChosen] = createSignal(0);
    let kept: Range | null = null;
    let asked = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    onCleanup(() => clearTimeout(timer));

    const inside = () => {
        const selection = document.getSelection();
        return !!box && !!selection?.rangeCount && box.contains(selection.anchorNode);
    };
    const marks = () => {
        if (!inside()) return;
        const now: Record<string, boolean> = {};
        for (const c of COMMANDS) {
            try {
                now[c.name] = c.command === 'formatBlock' ? document.queryCommandValue('formatBlock') === c.argument : document.queryCommandState(c.command);
            } catch {
                now[c.name] = false;
            }
        }
        setActive(now);
    };
    const changed = () => {
        setEmpty(!box || serialize(box) === '');
        marks();
        mention();
        props.onInput();
    };
    const run = (c: Command) => {
        box?.focus();
        // A second press on Quote takes it off again.
        if (c.command === 'formatBlock' && active()[c.name]) document.execCommand('formatBlock', false, 'div');
        else document.execCommand(c.command, false, c.argument);
        changed();
    };

    // ---------- Links ----------
    const startLink = () => {
        const selection = document.getSelection();
        kept = inside() && selection ? selection.getRangeAt(0).cloneRange() : null;
        setLinkError(false);
        setLinking(true);
        queueMicrotask(() => document.getElementById(`${id}-link`)?.focus());
    };
    const endLink = () => {
        setLinking(false);
        box?.focus();
        if (kept) {
            const selection = document.getSelection();
            selection?.removeAllRanges();
            selection?.addRange(kept);
        }
    };
    const addLink = () => {
        const input = document.getElementById(`${id}-link`) as HTMLInputElement | null;
        const href = safeHref(input?.value);
        if (!href) {
            setLinkError(true);
            input?.focus();
            return;
        }
        endLink();
        // With nothing selected the address itself is the link's words.
        if (!kept || kept.collapsed) document.execCommand('insertText', false, href);
        else document.execCommand('createLink', false, href);
        changed();
    };

    // ---------- Mentions ----------
    const before = (): { node: Text; text: string } | null => {
        const selection = document.getSelection();
        if (!inside() || !selection?.isCollapsed || selection.anchorNode?.nodeType !== 3) return null;
        return { node: selection.anchorNode as Text, text: (selection.anchorNode.nodeValue ?? '').slice(0, selection.anchorOffset) };
    };
    const mention = () => {
        clearTimeout(timer);
        const at = before();
        const found = at && mentionAt(at.text);
        if (!found || found.query.length < 2) {
            asked++;
            setPeople([]);
            return;
        }
        const mine = ++asked;
        timer = setTimeout(() => {
            (props.people ? props.people(found.query) : get<Profile[]>(`/search/profiles?q=${encodeURIComponent(found.query)}&limit=5`)).then(
                (list) => {
                    if (mine !== asked) return;
                    setPeople(list.filter((p) => p.handle).slice(0, 5));
                    setChosen(0);
                },
                () => mine === asked && setPeople([]),
            );
        }, 200);
    };
    const choose = (p: Profile) => {
        const at = before();
        const found = at && mentionAt(at.text);
        setPeople([]);
        if (!at || !found || !p.handle) return;
        const range = document.createRange();
        range.setStart(at.node, found.start);
        range.setEnd(at.node, at.text.length);
        const selection = document.getSelection();
        selection?.removeAllRanges();
        selection?.addRange(range);
        document.execCommand('insertText', false, `@${p.handle} `);
        changed();
    };

    const keydown = (e: KeyboardEvent) => {
        if (people().length) {
            if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
                e.preventDefault();
                setChosen((chosen() + (e.key === 'ArrowDown' ? 1 : people().length - 1)) % people().length);
                return;
            }
            if (e.key === 'Enter' || e.key === 'Tab') {
                e.preventDefault();
                choose(people()[chosen()]!);
                return;
            }
            if (e.key === 'Escape') {
                e.stopPropagation();
                asked++;
                setPeople([]);
                return;
            }
        }
        if (props.onKey?.(e)) return;
        if (e.key === 'Enter' && (e.metaKey || e.ctrlKey) && props.onSubmit) {
            e.preventDefault();
            props.onSubmit();
        }
    };
    /** What was pasted or dropped: its files to the composer, its words as plain text. Markup is never taken. */
    const take = (e: Event, data: DataTransfer | null) => {
        if (!data) return;
        e.preventDefault();
        const files = Array.from(data.files);
        const text = data.getData('text/plain');
        const names = new Set(files.map((f) => f.name));
        if (files.length && props.onFiles) props.onFiles(files);
        // What an office app copies is its text and a picture of it: the text is taken. A file copied from its folder may
        // come with its name for text, which nobody means to write.
        else if (files.length && text.split(/[\r\n]+/).every((line) => !line || names.has(line))) notify({ title: t('web.editor.no_files') });
        else if (text) {
            box?.focus();
            document.execCommand('insertText', false, text);
            changed();
        }
    };
    const select = () => marks();
    document.addEventListener('selectionchange', select);
    onCleanup(() => document.removeEventListener('selectionchange', select));

    return (
        <div class="editor" data-ui="editor" data-compact={props.compact ? '' : undefined}>
            <Show when={props.compact}>
                <button type="button" class="button ghost icon editor-tools-toggle" data-ui="editor-tools-toggle" aria-label={t('web.editor.tools')} title={t('web.editor.tools')} aria-expanded={toolsShown() ? 'true' : 'false'} onMouseDown={(e) => e.preventDefault()} onClick={() => setToolsShown(!toolsShown())}>
                    {glyph(MARKS)}
                </button>
            </Show>
            <div class="editor-tools" role="toolbar" aria-label={t('web.editor.tools')} aria-controls={id} hidden={!toolsShown()}>
                <For each={COMMANDS}>
                    {(c) => (
                        // mousedown is refused so the press doesn't take the selection out of the text.
                        <button type="button" class={`button ghost icon small editor-${c.name}`} data-ui={`editor-${c.name}`} aria-label={t(c.label)} title={t(c.label)} aria-pressed={active()[c.name] ? 'true' : 'false'} onMouseDown={(e) => e.preventDefault()} onClick={() => run(c)}>
                            {glyph(c.icon)}
                        </button>
                    )}
                </For>
                <button type="button" class="button ghost icon small" data-ui="editor-link" aria-label={t('web.editor.link')} title={t('web.editor.link')} aria-expanded={linking() ? 'true' : 'false'} onMouseDown={(e) => e.preventDefault()} onClick={() => (linking() ? endLink() : startLink())}>
                    {glyph(LINK)}
                </button>
            </div>
            <Show when={linking()}>
                <div class="editor-link" data-ui="editor-link-form">
                    <label class="visually-hidden" for={`${id}-link`}>
                        {t('web.editor.link.address')}
                    </label>
                    <input
                        id={`${id}-link`}
                        class="ui-input"
                        type="url"
                        inputmode="url"
                        placeholder="https://"
                        aria-invalid={linkError() ? 'true' : undefined}
                        aria-describedby={linkError() ? `${id}-link-error` : undefined}
                        onKeyDown={(e) => {
                            if (e.key === 'Enter') {
                                e.preventDefault();
                                addLink();
                            } else if (e.key === 'Escape') {
                                e.stopPropagation();
                                endLink();
                            }
                        }}
                    />
                    <button type="button" class="button small" data-ui="editor-link-add" onClick={addLink}>
                        {t('web.editor.link.add')}
                    </button>
                    <Show when={linkError()}>
                        <span class="field-error" id={`${id}-link-error`} role="alert">
                            {t('web.editor.link.invalid')}
                        </span>
                    </Show>
                </div>
            </Show>
            <div
                ref={(el: HTMLDivElement) => {
                    box = el;
                    fill(el, props.initial ?? '');
                    setEmpty(serialize(el) === '');
                    props.handle({
                        value: () => serialize(el),
                        set: (html) => {
                            fill(el, html);
                            setEmpty(serialize(el) === '');
                        },
                        focus: () => el.focus(),
                    });
                }}
                id={id}
                class="ui-input editor-text body prose"
                data-ui="editor-text"
                data-empty={empty() ? '' : undefined}
                data-placeholder={props.placeholder ?? ''}
                contenteditable="true"
                role="textbox"
                aria-multiline="true"
                aria-label={props.label}
                aria-invalid={props.invalid ? 'true' : undefined}
                aria-describedby={props.describedBy}
                aria-autocomplete="list"
                aria-controls={people().length ? `${id}-people` : undefined}
                aria-activedescendant={people().length ? `${id}-person-${chosen()}` : undefined}
                spellcheck={true}
                onInput={changed}
                onKeyDown={keydown}
                onPaste={(e) => take(e, e.clipboardData)}
                onDrop={(e) => take(e, e.dataTransfer)}
                onBlur={() => setTimeout(() => setPeople([]), 150)}
            />
            <Show when={people().length}>
                <ul class="editor-people" id={`${id}-people`} role="listbox" aria-label={t('web.editor.people')} data-ui="editor-people">
                    <For each={people()}>
                        {(p, i) => (
                            <li id={`${id}-person-${i()}`} role="option" aria-selected={chosen() === i() ? 'true' : 'false'} onMouseDown={(e) => e.preventDefault()} onClick={() => choose(p)}>
                                <span>{p.display_name}</span> <small class="muted">@{p.handle}</small>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
        </div>
    );
}
