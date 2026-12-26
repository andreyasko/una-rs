// Keeps the app's controls one set (docs/web-controls.md). Fails when, outside src/ui/:
//
// 1. a <button> doesn't carry the `button` class, an <input>, <select> or
//    <textarea> doesn't carry `ui-input`, or a wrapper's trigger
//    (`triggerClass`) isn't a `button`: the primitives in
//    src/ui/controls.css draw every control, so a raw one looks like none
//    of the others;
// 2. an icon button (`button icon`) has no name: no aria-label,
//    aria-labelledby or title, no visually hidden words, only an icon or
//    words hidden from screen readers;
// 3. a stylesheet gives a control its own shape or size: a rule whose
//    subject is a control (button, input, select, textarea, or a class the
//    sources put on one) sets border, border-radius, padding, height,
//    block-size, min-block-size, font or font-size;
// 4. a stylesheet sizes an icon or an avatar in pixels: a rule whose subject
//    is an svg, an `.icon` or a class naming an avatar sets width, height,
//    inline-size or block-size (or their min- and max-) to a number, not to
//    the ladder's tokens (`--icon-*`, `--avatar-*`, `--menu-chip*`,
//    `--control-*`). This one covers src/ui/ too: it's how the account
//    menu's icons drifted to 18 px beside the sidebar's 20;
// 5. a source draws Lucide icons itself: only frame/nav-icon.tsx and
//    frame/icon.tsx read icons.gen and icons-more.gen, and `Icon` takes its
//    size from where it is put.
//
// The exceptions: a JSX control listed in ALLOW below with why, and a CSS
// rule right after a comment that starts `control-exception:` (rule 3) or
// `size-exception:` (rule 4) and says why.
// check-build.mjs runs this over src/; test-checks.mjs over fixtures.
//
//   node scripts/controls.mjs [src]

import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

/** Controls outside the primitives, by a class they carry (in one file, or any): each says why. Rules for their classes aren't checked. */
export const ALLOW = [
    // A picture is the control: the button only makes it focusable and pressable, with nothing drawn around it.
    { file: 'member/parts.tsx', token: 'media-open' },
    // Studio's permission grids (permissions, roles): a mark in a table cell and a part's name, sized by the grid.
    { token: 'perm-cell' },
    { token: 'perm-name' },
    // The navigation's rows: its links and the buttons among them (More, the rail's toggle, the sidebar's tools and their menus' triggers) look alike (frame/nav.css).
    { token: 'nav-item' },
    // Settings' list of sections: links and the account switcher's buttons as rows of one list (settings/settings.css).
    { token: 'settings-link' },
];

const PRIMITIVE_CLASSES = new Set(['button', 'ui-input', 'chip', 'chip-x']);
/** The primitives' variants, surfaces, and sizes, which name no control of their own (`.small` is also the small-text utility). */
const MODIFIERS = new Set(['primary', 'secondary', 'ghost', 'danger', 'link', 'floating', 'pill', 'icon', 'mini', 'small', 'large', 'xlarge', 'wide']);
const own = (c) => !PRIMITIVE_CLASSES.has(c) && !MODIFIERS.has(c);
const FORBIDDEN = /^(border(-(width|style|block|inline|top|bottom|left|right)(-(start|end))?)?|border-radius|padding(-.*)?|height|block-size|min-height|min-block-size|font|font-size)$/;
const SKIPPED_INPUTS = new Set(['checkbox', 'radio', 'hidden', 'file', 'range', 'color']);

function walk(dir, pattern) {
    return readdirSync(dir).flatMap((name) => {
        const path = join(dir, name);
        return statSync(path).isDirectory() ? walk(path, pattern) : pattern.test(name) ? [path] : [];
    });
}

/** The end of a JSX tag that starts at `from` (its `<`): the index of its closing `>`. */
function tagEnd(text, from) {
    let depth = 0;
    let quote = null;
    for (let i = from + 1; i < text.length; i++) {
        const c = text[i];
        if (quote) {
            if (c === '\\') i++;
            else if (c === quote) quote = null;
        } else if (c === '"' || c === "'" || c === '`') quote = c;
        else if (c === '{') depth++;
        else if (c === '}') depth--;
        else if (c === '>' && depth === 0) return i;
    }
    return text.length;
}

/** An attribute's value as written: a string, or an expression in braces; null when it isn't there. */
function attribute(tag, name) {
    const m = new RegExp(`\\s${name}=`).exec(tag);
    if (!m) return null;
    let i = m.index + m[0].length;
    if (tag[i] === '"' || tag[i] === "'") return tag.slice(i + 1, tag.indexOf(tag[i], i + 1));
    if (tag[i] !== '{') return '';
    let depth = 0;
    for (let j = i; j < tag.length; j++) {
        if (tag[j] === '{') depth++;
        else if (tag[j] === '}' && --depth === 0) return tag.slice(i, j + 1);
    }
    return tag.slice(i);
}

/** The class names a class attribute can hold: the words of its strings, template literals included. */
function tokens(value) {
    if (value === null) return [];
    if (!value.startsWith('{')) return value.split(/\s+/).filter(Boolean);
    const words = [];
    for (const m of value.matchAll(/(["'`])((?:\\.|(?!\1)[^\\])*)\1/g)) words.push(...m[2].replace(/\$\{[^}]*\}/g, ' ').split(/\s+/));
    return words.filter((w) => /^[a-z][\w-]*$/.test(w));
}

const line = (text, at) => text.slice(0, at).split('\n').length;

/** The sources' controls: what each fails, and the classes they carry (for the stylesheets' check). */
function checkSources(src, failures) {
    const controlClasses = new Set();
    for (const file of walk(src, /\.tsx$/)) {
        const rel = relative(src, file).split('\\').join('/');
        if (rel.startsWith('ui/')) continue;
        // Comments blanked, lines kept: a comment may quote markup (`<input type="datetime-local">`).
        const text = readFileSync(file, 'utf8').replace(/\/\*[\s\S]*?\*\/|^\s*\/\/.*$/gm, (c) => c.replace(/[^\n]/g, ' '));
        for (const m of text.matchAll(/<(button|input|select|textarea|a|label)[\s>]/g)) {
            const end = tagEnd(text, m.index);
            const tag = text.slice(m.index, end + 1);
            const kind = m[1];
            const classes = tokens(attribute(tag, 'class'));
            let control = kind === 'button' || kind === 'select' || kind === 'textarea';
            if (kind === 'input') {
                const type = attribute(tag, 'type') ?? 'text';
                const types = type.startsWith('{') ? tokens(type) : [type];
                control = !(types.length > 0 && types.every((x) => SKIPPED_INPUTS.has(x))) && !classes.includes('visually-hidden');
            }
            // A spread with no class of its own (a field component's attributes): the class is the component's to check.
            if (attribute(tag, 'class') === null && /\{\.\.\./.test(tag)) continue;
            if (kind === 'a' || kind === 'label') control = classes.includes('button');
            if (!control) continue;
            const where = `${rel}:${line(text, m.index)}`;
            if (ALLOW.some((a) => (a.file === undefined || a.file === rel) && classes.includes(a.token))) continue;
            for (const c of classes) if (own(c)) controlClasses.add(c);
            const wants = kind === 'button' || kind === 'a' || kind === 'label' ? 'button' : 'ui-input';
            if (!classes.includes(wants) && !(kind === 'button' && classes.includes('chip-x'))) {
                failures.push(`${where}: <${kind}> without the ${wants} class (use the primitives, docs/web-controls.md)`);
                continue;
            }
            const inside = text.slice(end + 1, end + 600).split(`</${kind}>`)[0];
            const named = /\s(aria-label|aria-labelledby|title)=/.test(tag) || inside.includes('visually-hidden') || !/<svg|aria-hidden/.test(inside);
            if (classes.includes('icon') && !named) {
                failures.push(`${where}: an icon button without a name (aria-label, or words in a visually-hidden span)`);
            }
        }
        for (const m of text.matchAll(/\striggerClass=/g)) {
            const value = attribute(text.slice(m.index, m.index + 400), 'triggerClass');
            const classes = tokens(value);
            if (ALLOW.some((a) => (a.file === undefined || a.file === rel) && classes.includes(a.token))) continue;
            for (const c of classes) if (own(c)) controlClasses.add(c);
            if (!classes.includes('button')) failures.push(`${rel}:${line(text, m.index)}: a trigger without the button class`);
        }
    }
    return controlClasses;
}

/** A selector's subject: its last compound, without pseudo-classes, pseudo-elements and attribute selectors. */
function subject(selector) {
    const parts = selector
        .replace(/:(is|where|not|has)\((?:[^()]|\([^()]*\))*\)/g, '')
        .replace(/\[[^\]]*\]/g, '')
        .replace(/::?[\w-]+(\([^)]*\))?/g, '')
        .trim()
        .split(/\s*[\s>+~]\s*/);
    return parts[parts.length - 1] ?? '';
}

function checkStyles(src, controlClasses, failures) {
    for (const file of walk(src, /\.css$/)) {
        const rel = relative(src, file).split('\\').join('/');
        if (rel.startsWith('ui/')) continue;
        const text = readFileSync(file, 'utf8');
        // Rules, innermost: a selector list and its declarations, with the comment right before it.
        for (const m of text.matchAll(/(\/\*(?:(?!\*\/)[\s\S])*\*\/\s*)?([^{}]*?)\{([^{}]*)\}/g)) {
            const selectors = m[2].replace(/\/\*[\s\S]*?\*\//g, '').trim();
            if (!selectors || selectors.startsWith('@')) continue;
            if (/\/\*\s*control-exception:\s*\S/.test((m[1] ?? '') + m[2])) continue;
            const hits = selectors.split(',').filter((s) => {
                const subj = subject(s);
                if (/^(button|input|select|textarea)\b/.test(subj)) return true;
                return [...subj.matchAll(/\.([\w-]+)/g)].some(([, c]) => PRIMITIVE_CLASSES.has(c) || controlClasses.has(c));
            });
            if (hits.length === 0) continue;
            const props = m[3]
                .split(';')
                .map((d) => d.split(':'))
                .filter(([p, v]) => FORBIDDEN.test(p?.trim() ?? '') && !(p.trim() === 'font' && v?.trim() === 'inherit'))
                .map(([p]) => p.trim());
            if (props.length > 0) {
                const at = m.index + (m[1]?.length ?? 0) + m[2].search(/\S/);
                failures.push(`${rel}:${line(text, at)}: ${hits.map((s) => s.trim()).join(', ')} sets ${props.join(', ')} on a control (the primitives own shape and size; or say why in a /* control-exception: */ comment)`);
            }
        }
    }
}

const SIZED = /^(min-|max-)?(width|height|inline-size|block-size)$/;
const LADDER = /^var\(--(icon|avatar|menu-chip|control|tab-icon)[\w-]*(, ?var\(--(icon|avatar)[\w-]*\))?\)$/;

/** Rule 4: icons and avatars take the ladder's sizes (docs/web-controls.md, "Sizes come from tokens"). */
function checkSizes(src, failures) {
    for (const file of walk(src, /\.css$/)) {
        const rel = relative(src, file).split('\\').join('/');
        if (rel.endsWith('tokens.css') || rel.startsWith('showcase/')) continue;
        const text = readFileSync(file, 'utf8');
        for (const m of text.matchAll(/(\/\*(?:(?!\*\/)[\s\S])*\*\/\s*)?([^{}]*?)\{([^{}]*)\}/g)) {
            const selectors = m[2].replace(/\/\*[\s\S]*?\*\//g, '').trim();
            if (!selectors || selectors.startsWith('@')) continue;
            if (/\/\*\s*size-exception:\s*\S/.test((m[1] ?? '') + m[2])) continue;
            const literal = m[3].match(/--tab-icon\s*:\s*\d[^;]*/);
            if (literal) failures.push(`${rel}:${line(text, m.index + (m[1]?.length ?? 0) + m[2].search(/\S/))}: ${literal[0].trim()} (a tab's icon takes --icon-*)`);
            const hits = selectors.split(',').filter((sel) => {
                const subj = subject(sel);
                return /^svg\b/.test(subj) || /\.icon\b/.test(subj) || /\.[\w-]*avatar[\w-]*/.test(subj);
            });
            if (hits.length === 0) continue;
            const props = m[3]
                .split(';')
                .map((d) => d.split(':'))
                .filter(([p, v]) => SIZED.test(p?.trim() ?? '') && /\d/.test(v ?? '') && !LADDER.test(v.trim()) && !/^(100%|auto|none|0)$/.test(v.trim()))
                .map(([p, v]) => `${p.trim()}: ${v.trim()}`);
            if (props.length > 0) {
                const at = m.index + (m[1]?.length ?? 0) + m[2].search(/\S/);
                failures.push(`${rel}:${line(text, at)}: ${hits.map((x) => x.trim()).join(', ')} sets ${props.join(', ')} (icons take --icon-*, avatars --avatar-*; or say why in a /* size-exception: */ comment)`);
            }
        }
    }
    // Rule 5: one icon renderer.
    for (const file of walk(src, /\.tsx?$/)) {
        const rel = relative(src, file).split('\\').join('/');
        if (rel === 'frame/nav-icon.tsx' || rel === 'frame/icon.tsx') continue;
        const text = readFileSync(file, 'utf8');
        const m = text.match(/from\s+['"][./]*(?:frame\/)?icons(?:-more)?\.gen['"]/);
        if (m) failures.push(`${rel}:${line(text, m.index)}: draws icons itself (use Icon from frame/icon.tsx, sized by its slot)`);
    }
}

export function checkControls(src) {
    const failures = [];
    const controlClasses = checkSources(src, failures);
    checkStyles(src, controlClasses, failures);
    checkSizes(src, failures);
    return failures;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
    const src = process.argv[2] ?? fileURLToPath(new URL('../src/', import.meta.url));
    const failures = checkControls(src);
    for (const f of failures) console.error(f);
    console.log(`${failures.length} control(s) outside the primitives`);
    process.exit(failures.length > 0 ? 1 : 0);
}
