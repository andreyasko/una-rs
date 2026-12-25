// The composer's pure parts in Node (type stripping): what the editor writes
// out for each mark against what una-rs's sanitizer keeps, and the draft kept
// in the browser.
//
// - `serialize` (src/compose/rich.ts) over a small tree of plain objects
//   shaped like DOM nodes, built here from markup a browser's editing
//   commands leave. Every tag it writes must be one the sanitizer's allowlist
//   has (`TAGS` in crates/una-content/src/html.rs, read from the Rust source,
//   so the two can't part unnoticed), a link's only attribute is `href`, and
//   its scheme one the sanitizer lets through. scripts/e2e.mjs sends the same
//   marks through the real server and reads them back.
// - Hostile content (scripts, handlers, `javascript:` links, markup typed as
//   text) comes out inert.
// - Drafts (src/compose/draft.ts) are kept per account and profile, dropped
//   when old or malformed, and forgotten on sign-out or for another account.
//
//   node scripts/test-compose.mjs

import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const rich = await import('../src/compose/rich.ts');
const drafts = await import('../src/compose/draft.ts');
const kinds = await import('../src/compose/kinds.ts');

let failed = 0;
function expect(name, ok, observed) {
    if (!ok) failed += 1;
    console.log(`${ok ? 'PASS' : 'FAIL'}  ${name}${ok ? '' : `: ${JSON.stringify(observed)}`}`);
}

// ---------- A DOM-shaped tree from markup ----------
// Enough of a parser for the editor's own markup: tags, attributes in double quotes, text. Not a browser's:
// the browser check covers that.
const VOID = new Set(['br', 'hr', 'img']);
const unescape = (s) => s.replace(/&(amp|lt|gt|quot|nbsp);/g, (_, n) => ({ amp: '&', lt: '<', gt: '>', quot: '"', nbsp: ' ' })[n]);
function tree(markup) {
    const root = { nodeType: 1, nodeName: 'DIV', childNodes: [] };
    const stack = [root];
    for (const m of markup.matchAll(/<(\/?)([a-zA-Z0-9]+)((?:\s+[a-zA-Z-]+(?:="[^"]*")?)*)\s*\/?>|([^<]+)/g)) {
        const top = stack[stack.length - 1];
        if (m[4] !== undefined) top.childNodes.push({ nodeType: 3, nodeName: '#text', nodeValue: unescape(m[4]), childNodes: [] });
        else if (m[1]) stack.pop();
        else {
            const attributes = Object.fromEntries([...m[3].matchAll(/([a-zA-Z-]+)(?:="([^"]*)")?/g)].map((a) => [a[1].toLowerCase(), unescape(a[2] ?? '')]));
            const node = { nodeType: 1, nodeName: m[2].toUpperCase(), childNodes: [], getAttribute: (n) => attributes[n] ?? null };
            top.childNodes.push(node);
            if (!VOID.has(m[2].toLowerCase())) stack.push(node);
        }
    }
    return root;
}
const out = (markup) => rich.serialize(tree(markup));

// ---------- The sanitizer's allowlist, from its source ----------
const rust = readFileSync(fileURLToPath(new URL('../../crates/una-content/src/html.rs', import.meta.url)), 'utf8');
const tags = [...rust.match(/const TAGS: &\[&str\] = &\[([\s\S]*?)\];/)[1].matchAll(/"([a-z0-9]+)"/g)].map((m) => m[1]);
const schemes = [...rust.match(/url_schemes\(HashSet::from\(\[([^\]]*)\]/)[1].matchAll(/"([a-z]+)"/g)].map((m) => m[1]);
const linkAttributes = [...rust.match(/add_tag_attributes\("a", \[([^\]]*)\]/)[1].matchAll(/"([a-z]+)"/g)].map((m) => m[1]);
expect('the sanitizer’s allowlist is read from its source', tags.length >= 15 && schemes.includes('https') && linkAttributes.includes('href'), { tags, schemes, linkAttributes });
expect('every tag the editor writes is one the sanitizer keeps', rich.WRITES.every((t) => tags.includes(t)), rich.WRITES.filter((t) => !tags.includes(t)));

/** Whether the sanitizer would keep `html` as it is: its tags, a link's `href` alone, its schemes. */
function kept(html) {
    for (const m of html.matchAll(/<\/?([a-z0-9]+)([^>]*)>/g)) {
        if (!tags.includes(m[1]) || !rich.WRITES.includes(m[1])) return false;
        const attributes = m[2].trim();
        if (!attributes) continue;
        const href = /^href="([^"]*)"$/.exec(attributes);
        if (m[1] !== 'a' || !href || !schemes.includes(href[1].split(':')[0])) return false;
    }
    return !/<(?![/a-z])/.test(html);
}

// ---------- Each mark, as a browser's commands leave it ----------
const MARKS = [
    ['plain lines', '<div>One</div><div>Two</div>', '<p>One</p><p>Two</p>'],
    ['text typed straight in', 'One<br>Two', '<p>One<br>Two</p>'],
    ['bold', '<div>a <b>bold</b> word</div>', '<p>a <strong>bold</strong> word</p>'],
    ['bold as strong', '<p>a <strong>bold</strong></p>', '<p>a <strong>bold</strong></p>'],
    ['italic', '<div><i>it</i> and <em>em</em></div>', '<p><em>it</em> and <em>em</em></p>'],
    ['underline', '<div><u>under</u></div>', '<p><u>under</u></p>'],
    ['strikethrough', '<div><strike>gone</strike> <s>s</s> <del>del</del></div>', '<p><s>gone</s> <s>s</s> <s>del</s></p>'],
    ['code', '<div>run <code>ls -la</code></div>', '<p>run <code>ls -la</code></p>'],
    ['nested marks', '<div><b><i>both</i></b></div>', '<p><strong><em>both</em></strong></p>'],
    ['a link', '<div><a href="https://example.com/a?b=1&amp;c=2">link</a></div>', '<p><a href="https://example.com/a?b=1&amp;c=2">link</a></p>'],
    ['a mail link', '<div><a href="mailto:a@example.com">write</a></div>', '<p><a href="mailto:a@example.com">write</a></p>'],
    ['a bulleted list', '<ul><li>one</li><li>two</li></ul>', '<ul><li>one</li><li>two</li></ul>'],
    ['a numbered list', '<ol><li>one</li><li><b>two</b></li></ol>', '<ol><li>one</li><li><strong>two</strong></li></ol>'],
    ['a nested list', '<ul><li>one<ul><li>inner</li></ul></li></ul>', '<ul><li>one<ul><li>inner</li></ul></li></ul>'],
    ['a quote', '<blockquote>said</blockquote>', '<blockquote><p>said</p></blockquote>'],
    ['a quote of lines', '<blockquote><div>one</div><div>two</div></blockquote>', '<blockquote><p>one</p><p>two</p></blockquote>'],
    ['preformatted text', '<pre>a &lt; b\n  c</pre>', '<pre>a &lt; b\n  c</pre>'],
    ['a line break in a paragraph', '<div>one<br>two</div>', '<p>one<br>two</p>'],
];
for (const [name, markup, want] of MARKS) {
    const got = out(markup);
    expect(`${name}: written as the sanitizer keeps it`, got === want && kept(got), got);
}

// ---------- What a browser leaves that means nothing ----------
expect('an empty editor writes nothing', out('') === '' && out('<div><br></div>') === '' && out('<br>') === '' && out('<p>  </p>') === '');
expect('empty lines and the browser’s closing break are dropped', out('<div>One</div><div><br></div><div>Two<br></div>') === '<p>One</p><p>Two</p>');
expect('spans, fonts and styles leave their words', out('<div><span style="color:red"><font face="x">red</font></span></div>') === '<p>red</p>');
expect('a heading the sanitizer has no tag for is a paragraph', out('<h1>Big</h1><h5>Least</h5>') === '<p>Big</p><p>Least</p>');
expect('headings and rules written elsewhere are kept through an edit', out('<h2>Part <b>one</b></h2><p>a</p><hr><h3>b</h3><h4>c</h4>') === '<h2>Part <strong>one</strong></h2><p>a</p><hr><h3>b</h3><h4>c</h4>', out('<h2>Part <b>one</b></h2><p>a</p><hr><h3>b</h3><h4>c</h4>'));
expect('a heading with nothing in it is left out', out('<h2> <br></h2><p>a</p>') === '<p>a</p>');
expect('a no-break space is a space', out('<div>a&nbsp; b</div>') === '<p>a  b</p>');
expect('an empty mark is dropped', out('<div>a<b></b>b</div>') === '<p>ab</p>');
expect('an empty list is dropped', out('<ul><li><br></li></ul>') === '');

// ---------- Hostile content ----------
expect('markup typed as text is text', out('&lt;img src=x onerror=alert(1)&gt;') === '<p>&lt;img src=x onerror=alert(1)&gt;</p>');
expect('a script leaves nothing, not even its text', out('<div>a<script>alert(1)</script>b</div><style>p{}</style>') === '<p>ab</p>');
{
    // As a page's parser names them: an element of another namespace keeps its own case.
    const svg = { nodeType: 1, nodeName: 'svg', childNodes: [{ nodeType: 1, nodeName: 'script', childNodes: [{ nodeType: 3, nodeName: '#text', nodeValue: 'alert(1)', childNodes: [] }] }] };
    const odd = { nodeType: 1, nodeName: 'constructor', childNodes: [{ nodeType: 3, nodeName: '#text', nodeValue: 'words', childNodes: [] }] };
    const got = rich.serialize({ nodeType: 1, nodeName: 'DIV', childNodes: [svg, odd] });
    expect('an element of another namespace, or with an object’s own name, writes no tag', got === '<p>words</p>', got);
}
expect('an image, a frame and an object are dropped', out('<div>a<img src="x" onerror="alert(1)"><iframe src="https://evil.example"></iframe>b</div>') === '<p>ab</p>');
expect('handlers and other attributes are dropped', out('<div onclick="x()"><b onmouseover="x()" style="x">b</b><a href="https://example.com" onclick="x()" target="_blank">l</a></div>') === '<p><strong>b</strong><a href="https://example.com">l</a></p>');
for (const href of ['javascript:alert(1)', ' JaVaScRiPt:alert(1)', 'data:text/html,x', 'vbscript:x', 'java\tscript:alert(1)', '//evil.example', '/local', 'file:///etc/passwd']) {
    const got = out(`<div><a href="${href}">l</a></div>`);
    expect(`a link to ${JSON.stringify(href)} is no link`, got === '<p>l</p>', got);
}
expect('a quote in an address can’t close the attribute', out('<div><a href="https://example.com/&quot;onmouseover=&quot;x">l</a></div>') === '<p><a href="https://example.com/&quot;onmouseover=&quot;x">l</a></p>');
expect('everything written above is what the sanitizer keeps', kept(out('<div onclick="x()"><b>b</b><a href="https://example.com">l</a></div><ul><li>x</li></ul><blockquote>q</blockquote>')));
expect('the check itself refuses what the sanitizer would change', !kept('<p><img src="x"></p>') && !kept('<a href="javascript:x">l</a>') && !kept('<a href="https://x" target="_blank">l</a>') && !kept('<h1>x</h1>'));

// ---------- Addresses, mentions, words ----------
expect('a bare domain gets https', rich.safeHref('example.com/page') === 'https://example.com/page' && rich.safeHref('  https://example.com ') === 'https://example.com');
expect('words that are no address are refused', rich.safeHref('not a link') === null && rich.safeHref('') === null && rich.safeHref('word') === null);
expect('the first address in a text is found, without the sentence’s stop', rich.firstUrl('see https://example.com/a?b=1. and http://two.example') === 'https://example.com/a?b=1' && rich.firstUrl('none here') === null);
expect('the words of written HTML', rich.plain('<p>a &amp; <strong>b</strong></p><ul><li>c</li></ul>') === 'a & b\nc' && rich.plain('') === '');
expect('a handle being typed is found at a word’s start', JSON.stringify(rich.mentionAt('hello @ann')) === '{"query":"ann","start":6}' && rich.mentionAt('@a')?.start === 0);
expect('an email address is no mention', rich.mentionAt('mail a@exa') === null && rich.mentionAt('hello @') === null && rich.mentionAt('hello @ann ') === null);

// ---------- Drafts ----------
function memory() {
    const data = new Map();
    return {
        data,
        getItem: (k) => (data.has(k) ? data.get(k) : null),
        setItem: (k, v) => void data.set(k, String(v)),
        removeItem: (k) => void data.delete(k),
        key: (i) => [...data.keys()][i] ?? null,
        get length() {
            return data.size;
        },
    };
}
const s = memory();
const mine = drafts.draftKey('100', '200', 'new');
const other = drafts.draftKey('100', '201', 'new');
const theirs = drafts.draftKey('900', '901', 'new');
const draft = { html: '<p>Half a thought</p>', audience: 'friends', roles: [], poll: null };
drafts.writeDraft(mine, draft, 1000, s);
drafts.writeDraft(other, { ...draft, html: '<p>As the other profile</p>' }, 1000, s);
drafts.writeDraft(theirs, { ...draft, html: '<p>Someone else</p>' }, 1000, s);
s.setItem('una.locale', 'en');
expect('a draft is read back as it was kept', drafts.readDraft(mine, 2000, s)?.html === draft.html && drafts.readDraft(mine, 2000, s)?.audience === 'friends');
expect('each profile has its own draft', drafts.readDraft(other, 2000, s)?.html === '<p>As the other profile</p>' && mine !== other);
expect('a key can’t be made to reach outside drafts', drafts.draftKey('1.2', '../x', 'new evil') === 'una.draft.12.x.newevil');
expect('an old draft is dropped when read', drafts.readDraft(mine, 1000 + drafts.MAX_AGE + 1, s) === null && !s.data.has(mine));
drafts.writeDraft(mine, draft, 1000, s);
drafts.writeDraft(mine, { ...draft, html: '' }, 1000, s);
expect('an empty draft removes what was kept', !s.data.has(mine));
drafts.writeDraft(mine, { html: '', audience: null, roles: [], poll: { question: 'Tea?', options: ['Yes', ''], hidden_results: false } }, 1000, s);
expect('a poll alone is worth keeping', drafts.readDraft(mine, 1000, s)?.poll?.question === 'Tea?');
s.setItem(mine, '{"html": 5}');
expect('something that isn’t a draft reads as none, and is removed', drafts.readDraft(mine, 1000, s) === null && !s.data.has(mine));
s.setItem(mine, 'not json');
expect('broken storage reads as none', drafts.readDraft(mine, 1000, s) === null);
drafts.writeDraft(mine, draft, 1000, s);
drafts.forgetDrafts('100', s);
expect('another account signing in forgets the others’ drafts, not its own', s.data.has(mine) && s.data.has(other) && !s.data.has(theirs));
drafts.forgetDrafts(undefined, s);
expect('signing out forgets every draft, and nothing else', !s.data.has(mine) && !s.data.has(other) && s.data.get('una.locale') === 'en');
const throwing = { getItem: () => { throw new Error('blocked'); }, setItem: () => { throw new Error('blocked'); }, removeItem: () => {}, key: () => null, length: 0 };
drafts.writeDraft(mine, draft, 1000, throwing);
expect('storage that throws keeps nothing and breaks nothing', drafts.readDraft(mine, 1000, throwing) === null);
expect('no storage at all is the same', drafts.readDraft(mine, 1000, null) === null && (drafts.writeDraft(mine, draft, 1000, null), drafts.forgetDrafts(undefined, null), true));

// ---------- More to create ----------
const menu = [
    { href: '/feed#compose', label: 'Update', icon: 'pencil' },
    { href: '/posts/new', label: 'Post', icon: 'file-text' },
    { href: '/events/new', label: 'Event', icon: 'calendar' },
    { href: '/groups/new', label: 'Group', icon: 'users' },
];
const feed = kinds.otherKinds(menu, null);
expect('the feed’s box offers every kind but its own update', JSON.stringify(feed.map((k) => k.href)) === JSON.stringify(['/posts/new', '/events/new', '/groups/new']), feed);
const inGroup = kinds.otherKinds(menu, '42 x');
expect('a group’s box opens each form in that group, and offers no new group', JSON.stringify(inGroup.map((k) => k.href)) === JSON.stringify(['/posts/new?context_id=42%20x', '/events/new?context_id=42%20x']), inGroup);
expect('an address with a query keeps it', kinds.otherKinds([{ href: '/files/new?kind=video', label: 'Video' }], '7')[0].href === '/files/new?kind=video&context_id=7');

console.log(failed ? `\n${failed} failed` : '\nall passed');
process.exit(failed ? 1 : 0);
