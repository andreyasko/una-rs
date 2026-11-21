// HTML as a normalized tree: the JavaScript twin of
// crates/una-web/src/public/tree.rs, for the snapshot guardrail
// (test-blocks.mjs). The two must write the same text for the same markup:
//
// - comments and declarations go; character references are decoded;
// - text has its runs of white space made one space and is trimmed; text
//   that is only white space goes; adjacent text is one;
// - attributes are sorted by name, a `class`'s names sorted and deduplicated
//   (an empty one goes);
// - one node a line, two spaces a level: `<tag name="value" …>`, text and
//   attribute values as JSON strings.

const VOID = new Set(['area', 'base', 'br', 'col', 'embed', 'hr', 'img', 'input', 'link', 'meta', 'source', 'track', 'wbr']);
const NAMED = { amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", nbsp: ' ' };

function decode(text) {
    return text.replace(/&([^;&]{1,10});/g, (whole, name) => {
        if (name in NAMED) return NAMED[name];
        const m = /^#(?:[xX]([0-9a-fA-F]+)|([0-9]+))$/.exec(name);
        if (!m) return whole;
        const code = m[1] !== undefined ? parseInt(m[1], 16) : parseInt(m[2], 10);
        try {
            return String.fromCodePoint(code);
        } catch {
            return whole;
        }
    });
}

function sorted(attributes) {
    const out = [];
    for (const [name, value] of attributes) {
        if (name === 'class') {
            const names = [...new Set(value.split(/\s+/).filter(Boolean))].sort();
            if (names.length) out.push([name, names.join(' ')]);
        } else out.push([name, value]);
    }
    // As Rust sorts (name, value) pairs: by name, then value, by code point.
    return out.sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : a[1] < b[1] ? -1 : a[1] > b[1] ? 1 : 0));
}

function openTag(text) {
    const nameEnd = text.search(/[\s>/]/);
    if (nameEnd < 0) throw new Error("a tag isn't closed");
    const tag = text.slice(0, nameEnd).toLowerCase();
    let rest = text.slice(nameEnd);
    const attributes = [];
    for (;;) {
        rest = rest.replace(/^\s+/, '');
        if (rest.startsWith('/>')) return [tag, sorted(attributes), true, rest.slice(2)];
        if (rest.startsWith('>')) return [tag, sorted(attributes), false, rest.slice(1)];
        if (!rest) throw new Error(`<${tag}> isn't closed`);
        let end = rest.search(/[\s=>/]/);
        if (end < 0) end = rest.length;
        if (end === 0) {
            rest = rest.slice(1);
            continue;
        }
        const name = rest.slice(0, end).toLowerCase();
        rest = rest.slice(end).replace(/^\s+/, '');
        let value = '';
        if (rest.startsWith('=')) {
            const after = rest.slice(1).replace(/^\s+/, '');
            const quote = after[0];
            if (quote === '"' || quote === "'") {
                const close = after.indexOf(quote, 1);
                if (close < 0) throw new Error("an attribute isn't closed");
                value = decode(after.slice(1, close));
                rest = after.slice(close + 1);
            } else {
                let stop = after.search(/[\s>]/);
                if (stop < 0) stop = after.length;
                value = decode(after.slice(0, stop));
                rest = after.slice(stop);
            }
        }
        attributes.push([name, value]);
    }
}

export function normalize(html) {
    const stack = [{ tag: '', attributes: [], children: [] }];
    const push = (node) => {
        const children = stack[stack.length - 1].children;
        const last = children[children.length - 1];
        if (node.text !== undefined && last && last.text !== undefined) last.text += node.text;
        else children.push(node);
    };
    let rest = html;
    while (rest) {
        if (rest.startsWith('<!--')) {
            const end = rest.indexOf('-->', 4);
            if (end < 0) throw new Error("a comment isn't closed");
            rest = rest.slice(end + 3);
        } else if (rest.startsWith('<!')) {
            const end = rest.indexOf('>');
            if (end < 0) throw new Error("a declaration isn't closed");
            rest = rest.slice(end + 1);
        } else if (rest.startsWith('</')) {
            const end = rest.indexOf('>');
            if (end < 0) throw new Error("a closing tag isn't closed");
            const tag = rest.slice(2, end).trim().toLowerCase();
            rest = rest.slice(end + 1);
            const open = stack.pop();
            if (!open || open.tag !== tag || stack.length === 0) throw new Error(`</${tag}> closes <${open?.tag}>`);
            push({ tag, attributes: open.attributes, children: open.children });
        } else if (/^<[A-Za-z]/.test(rest)) {
            const [tag, attributes, selfClosed, after] = openTag(rest.slice(1));
            rest = after;
            if (selfClosed || VOID.has(tag)) push({ tag, attributes, children: [] });
            else stack.push({ tag, attributes, children: [] });
        } else {
            let end = rest.indexOf('<', 1);
            if (end < 0) end = rest.length;
            push({ text: decode(rest.slice(0, end)) });
            rest = rest.slice(end);
        }
    }
    if (stack.length !== 1) throw new Error(`<${stack[stack.length - 1].tag}> isn't closed`);
    let out = '';
    const write = (nodes, depth) => {
        for (const node of nodes) {
            if (node.text !== undefined) {
                const text = node.text.split(/\s+/).filter(Boolean).join(' ');
                if (text) out += `${'  '.repeat(depth)}${JSON.stringify(text)}\n`;
            } else {
                out += `${'  '.repeat(depth)}<${node.tag}`;
                for (const [name, value] of node.attributes) out += ` ${name}=${JSON.stringify(value)}`;
                out += '>\n';
                write(node.children, depth + 1);
            }
        }
    };
    write(stack[0].children, 0);
    return out;
}
