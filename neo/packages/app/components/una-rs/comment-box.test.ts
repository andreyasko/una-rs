/**
 * The comment box of an item's page, drawn by React from the app's own `block.tsx` and
 * `actions.tsx`. What they import is stood in for: a container draws its children, the text
 * box and the button only note what they were given, and everything else draws nothing, so
 * no browser is needed.
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import ts from 'typescript';

const require = createRequire(import.meta.url);
const here = (file: string) => fileURLToPath(new URL(file, import.meta.url));

type Props = Record<string, any>;
type Viewer = { can_comment: boolean } | false;

function app() {
    const screen: { box: Props | null; send: Props | null; waiting: number } = { box: null, send: null, waiting: 0 };
    const state = { viewer: { can_comment: true } as Viewer, answer: { status: 'refused', error: {} } as Props, sent: [] as Props[] };
    const React = require('react');

    /** Draws nothing, and notes its props under `name` while it is on screen. */
    const noted = (name: 'box' | 'send') => (props: Props) => {
        React.useEffect(() => {
            screen[name] = props;
        });
        React.useEffect(() => () => void (screen[name] = null), []);
        return null;
    };
    const children = (props: Props) => props.children ?? null;
    const known: Record<string, Props> = {
        'app/context/user': { useCurrentUser: () => ({ currentUser: state.viewer }) },
        'app/design/view': { View: children, Row: children },
        'app/design/controls': { InputMulti: noted('box'), NeoButton: noted('send') },
        'app/components/block-wrapper': { BlockWrapper: children },
        'react-i18next': { useTranslation: () => ({ t: (key: string) => key }) },
        'app/lib/una-rs/pending': {
            useWaiting: () => {
                screen.waiting++;
                return [];
            },
            send: async (write: Props) => {
                state.sent.push(write);
                return state.answer;
            },
        },
    };
    const anything = (named: Props = {}): Props =>
        new Proxy(named, { get: (target, name) => (name === '__esModule' ? true : name in target ? target[name as string] : () => null) });

    const load = (file: string): Props => {
        const { outputText } = ts.transpileModule(readFileSync(here(file), 'utf8'), {
            fileName: file,
            compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022, jsx: ts.JsxEmit.ReactJSX, esModuleInterop: true },
        });
        const module = { exports: {} as Props };
        const wanted = (id: string) => {
            if (id === 'react' || id === 'react/jsx-runtime') return require(id);
            if (id === './actions') return load('./actions.tsx');
            return anything(known[id]);
        };
        new Function('require', 'module', 'exports', outputText)(wanted, module, module.exports);
        return module.exports;
    };
    const Block = load('./block.tsx').default;

    (globalThis as Props).IS_REACT_ACT_ENVIRONMENT = true;
    const page: Props = { nodeType: 1, nodeName: 'DIV', tagName: 'DIV', namespaceURI: 'http://www.w3.org/1999/xhtml', addEventListener() {}, removeEventListener() {} };
    page.ownerDocument = { nodeType: 9, addEventListener() {}, removeEventListener() {}, defaultView: null, activeElement: null };
    (globalThis as Props).window ??= globalThis;
    (globalThis as Props).HTMLIFrameElement ??= class {};
    const root = require('react-dom/client').createRoot(page);
    const block = { id: '1', kind: 'social.comments', title: '', endpoint: '/api/v1/content/7/comments', data: null };
    const act = (work: () => unknown) => React.act(async () => void (await work()));
    const draw = (viewer: Viewer) => {
        state.viewer = viewer;
        return act(() => root.render(React.createElement(Block, { data: block, blockWrapperProps: {}, extraProps: {} })));
    };
    return {
        screen,
        state,
        draw,
        /** What the box holds; `null` when there is none. */
        text: (): string | null => screen.box?.value ?? null,
        write: (words: string) => act(() => screen.box!.onChangeText(words)),
        send: () => act(() => screen.send!.onPress()),
        leave: () => act(() => root.unmount()),
    };
}

test('a half-written comment outlives comments being switched off', async () => {
    const { draw, write, leave, text } = app();
    await draw({ can_comment: true });
    assert.equal(text(), '');
    await write('Half a comment');
    await draw({ can_comment: false });
    assert.equal(text(), 'Half a comment');
    await draw({ can_comment: true });
    assert.equal(text(), 'Half a comment');
    await leave();
});

test('an empty box goes while comments are off, and comes back with them', async () => {
    const { draw, write, leave, text } = app();
    await draw({ can_comment: false });
    assert.equal(text(), null);
    await draw({ can_comment: true });
    assert.equal(text(), '');
    await write('Never mind');
    await draw({ can_comment: false });
    await write('');
    assert.equal(text(), null);
    await leave();
});

test('a refused comment stays in the box, a sent one leaves it', async () => {
    const { state, draw, write, send, leave, text } = app();
    await draw({ can_comment: true });
    await write('Too late');
    await draw({ can_comment: false });
    await send();
    assert.equal(text(), 'Too late');
    state.answer = { status: 'sent', data: {} };
    await draw({ can_comment: true });
    await send();
    assert.equal(text(), '');
    assert.deepEqual(state.sent.map((write) => write.body.body), ['Too late', 'Too late']);
    await leave();
});

test('what waits to be sent shows whether or not comments are on', async () => {
    const { screen, draw, leave } = app();
    await draw({ can_comment: false });
    assert.ok(screen.waiting > 0);
    await leave();
});

test('a guest gets no box', async () => {
    const { draw, leave, text } = app();
    await draw(false);
    assert.equal(text(), null);
    await leave();
});
