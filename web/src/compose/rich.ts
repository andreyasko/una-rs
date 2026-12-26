/**
 * The composer's rich text, as una-rs's sanitizer keeps it
 * (crates/una-content/src/html.rs): what the editor's DOM is written out as
 * before it is sent as `body_html`. The sanitizer defines the HTML; this
 * writes only tags it keeps (scripts/test-compose.mjs reads the allowlist
 * from the Rust source and fails when the two part), so what the author sees
 * while writing is what the post shows.
 *
 * A browser's editing commands leave their own markup (`<b>`, `<i>`,
 * `<strike>`, `<div>` lines, `<span style>`): `serialize` walks the nodes and
 * writes the marks by their meaning, text escaped, attributes dropped but a
 * link's `href`, and that only for the schemes the sanitizer lets through.
 * Nothing here reads or writes `innerHTML`; it takes nodes and returns a
 * string, so Node runs it in the tests over plain objects.
 */

/** What `serialize` reads of a node: the DOM's own shape. */
export type RichNode = {
    nodeType: number;
    nodeName: string;
    nodeValue?: string | null;
    childNodes: ArrayLike<RichNode>;
    getAttribute?: (name: string) => string | null;
};

/** The tags the editor writes: a subset of the sanitizer's. */
export const WRITES = ['p', 'br', 'strong', 'em', 'u', 's', 'a', 'ul', 'ol', 'li', 'blockquote', 'code', 'pre', 'h2', 'h3', 'h4', 'hr'] as const;

const MARKS = new Map(Object.entries({ B: 'strong', STRONG: 'strong', I: 'em', EM: 'em', U: 'u', S: 's', STRIKE: 's', DEL: 's', CODE: 'code' }));
const BLOCKS = new Set(['P', 'DIV', 'UL', 'OL', 'LI', 'BLOCKQUOTE', 'PRE', 'H1', 'H2', 'H3', 'H4', 'H5', 'H6', 'HR', 'SECTION', 'ARTICLE', 'HEADER', 'FOOTER', 'TABLE', 'TR']);
/** The headings the sanitizer keeps; another is a paragraph. */
const HEADINGS = new Set(['H2', 'H3', 'H4']);
const SKIPPED = new Set(['SCRIPT', 'STYLE', 'TEMPLATE', 'IFRAME', 'OBJECT', 'EMBED', 'SVG', 'MATH', 'NOSCRIPT', 'TITLE', 'HEAD', 'META', 'LINK']);

const ESCAPES: Record<string, string> = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' };
/** Text as HTML text: a no-break space, which browsers put where two spaces meet, is a space again. */
export const escape = (text: string) => text.replace(/ /g, ' ').replace(/[&<>"]/g, (c) => ESCAPES[c]!);

/**
 * A link's address as the sanitizer lets it through (`http`, `https`, `mailto`), or null. A bare `example.com/page`
 * gets `https://`; anything with another scheme (`javascript:`, `data:`) is no link.
 */
export function safeHref(raw: string | null | undefined): string | null {
    const value = (raw ?? '').trim();
    if (!value || /[\u0000-\u001f\u007f\s]/.test(value)) return null;
    if (/^mailto:[^@\s]+@[^@\s]+$/i.test(value)) return value;
    if (/^https?:\/\/[^/\s]+/i.test(value)) return value;
    if (/^[a-z][a-z0-9+.-]*:/i.test(value) || value.startsWith('/') || value.startsWith('#')) return null;
    return /^[^\s/@:]+\.[^\s/@:.]{2,}(?:[/?#].*)?$/.test(value) ? `https://${value}` : null;
}

const children = (node: RichNode): RichNode[] => Array.from(node.childNodes);
/** An element's name in capitals, whatever its namespace: an `<svg>` parsed in a page is `svg`. */
const nameOf = (node: RichNode) => node.nodeName.toUpperCase();
const isBlock = (node: RichNode) => node.nodeType === 1 && BLOCKS.has(nameOf(node));
const isList = (node: RichNode) => nameOf(node) === 'UL' || nameOf(node) === 'OL';

/** A node's text, as it is: for `<pre>`. */
function text(node: RichNode): string {
    if (node.nodeType === 3) return node.nodeValue ?? '';
    if (node.nodeType !== 1 || SKIPPED.has(nameOf(node))) return '';
    if (nameOf(node) === 'BR') return '\n';
    return children(node).map(text).join('');
}

/** Inline content: text, line breaks and marks. A block met here (inside a mark) gives its words. */
function inline(node: RichNode): string {
    if (node.nodeType === 3) return escape(node.nodeValue ?? '');
    if (node.nodeType !== 1 || SKIPPED.has(nameOf(node))) return '';
    if (nameOf(node) === 'BR') return '<br>';
    const inner = children(node).map(inline).join('');
    if (!inner) return '';
    const mark = MARKS.get(nameOf(node));
    if (mark) return `<${mark}>${inner}</${mark}>`;
    if (nameOf(node) === 'A') {
        const href = safeHref(node.getAttribute?.('href'));
        return href ? `<a href="${escape(href)}">${inner}</a>` : inner;
    }
    return isBlock(node) ? `${inner} ` : inner;
}

/** A line with the breaks and spaces at its ends taken off; empty when nothing is left to read. */
function line(html: string): string {
    const trimmed = html.replace(/^(?:\s|<br>)+|(?:\s|<br>)+$/g, '');
    return /[^\s]/.test(trimmed.replace(/<[^>]*>/g, '')) ? trimmed : '';
}

function listItem(node: RichNode): string {
    const own = line(children(node).filter((c) => !isList(c)).map(inline).join(''));
    const nested = children(node).filter(isList).map(list).join('');
    return own || nested ? `<li>${own}${nested}</li>` : '';
}

function list(node: RichNode): string {
    const tag = nameOf(node) === 'OL' ? 'ol' : 'ul';
    const items = children(node)
        // A browser may leave a nested list beside the items instead of inside one.
        .map((c) => (nameOf(c) === 'LI' ? listItem(c) : isList(c) ? `<li>${list(c)}</li>` : ''))
        .join('');
    return items ? `<${tag}>${items}</${tag}>` : '';
}

/** A container's content as blocks: paragraphs for runs of inline content, and the blocks among them. */
function blocks(node: RichNode): string[] {
    const out: string[] = [];
    let run = '';
    const flush = () => {
        const p = line(run);
        if (p) out.push(`<p>${p}</p>`);
        run = '';
    };
    for (const child of children(node)) {
        if (!isBlock(child)) {
            run += inline(child);
            continue;
        }
        flush();
        if (isList(child)) out.push(list(child));
        else if (nameOf(child) === 'LI') out.push(`<ul>${listItem(child)}</ul>`);
        else if (nameOf(child) === 'BLOCKQUOTE') {
            const inner = blocks(child).join('');
            if (inner) out.push(`<blockquote>${inner}</blockquote>`);
        } else if (nameOf(child) === 'PRE') {
            const code = text(child).replace(/\n+$/, '');
            if (code.trim()) out.push(`<pre>${escape(code)}</pre>`);
        } else if (nameOf(child) === 'HR') out.push('<hr>');
        else if (HEADINGS.has(nameOf(child))) {
            // No button makes one, but text written elsewhere has them, and an edit keeps them.
            const words = line(children(child).map(inline).join(''));
            if (words) out.push(`<${nameOf(child).toLowerCase()}>${words}</${nameOf(child).toLowerCase()}>`);
        } else out.push(...blocks(child));
    }
    flush();
    return out.filter(Boolean);
}

/** The editor's content as the `body_html` to send: only what the sanitizer keeps. Empty when nothing was written. */
export const serialize = (root: RichNode): string => blocks(root).join('');

/** The words of serialized HTML, for counting and for telling an empty post. */
export const plain = (html: string): string =>
    html
        .replace(/<\/(?:p|li|blockquote|pre|h[234])>|<br>/g, '\n')
        .replace(/<[^>]*>/g, '')
        .replace(/&(amp|lt|gt|quot);/g, (_, n: string) => ({ amp: '&', lt: '<', gt: '>', quot: '"' })[n]!)
        .trim();

/** The first web address in `text`, for the link preview; null when there is none. */
export function firstUrl(text: string): string | null {
    const found = /https?:\/\/[^\s<>"')\]]+/i.exec(text);
    return found ? found[0].replace(/[.,;:!?]+$/, '') : null;
}

/** The `@handle` being typed just before the caret, if one is: at a word's start, as una-rs reads mentions. */
export function mentionAt(before: string): { query: string; start: number } | null {
    const found = /(^|[^\p{L}\p{N}_])@([A-Za-z0-9_]{1,30})$/u.exec(before);
    return found ? { query: found[2]!, start: before.length - found[2]!.length - 1 } : null;
}
