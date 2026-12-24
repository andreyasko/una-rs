// A page's columns (docs/web-frame.md, "The columns' edges"): the gap between two is the page's whole 16 px whatever
// frames their blocks have, and a drag on the edge between them, or its keys, sets the side column's width, which this
// browser keeps. Run by scripts/e2e.mjs in the owner's session; `E2E_ONLY=columns` runs it alone, and `E2E_ONLY=smoke`
// with the rest of what every pull request runs. It makes three pages and a discussion, and deletes them.

const GAP = 16;
const EDGE = '[data-ui="column-edge"]';

/** Runs the checks. `confirmed` and `admin`: the owner's Node session, which makes the pages. */
export async function columnChecks({ api, admin, confirmed, js, until, go, check, send, sleep, key, viewport }) {
    const S = 'columns';
    const tag = Date.now().toString(36);
    const made = [];
    const block = (cell, kind, bg, padding, params = {}) => ({ cell, kind, title: 'Block', params, design: { frame: { title: true, bg, padding } } });
    const page = async (name, layout, blocks) => {
        const uri = `/discussions/columns-${name}-${tag}`;
        await confirmed(admin);
        made.push((await api('POST', '/admin/layout/pages', { uri, layout, title: 'Columns', blocks }, admin.token)).id);
        return uri;
    };
    const drawn = (n = 1) => until(`document.documentElement.dataset.ready !== undefined && document.querySelectorAll('.discussion-row').length > 0 && document.querySelectorAll('${EDGE}').length === ${n}`, 10000);
    // The columns' own boxes (a pinned column's padding is not its width), and what in them reaches out of its column.
    const columns = () => js(`(() => {
        const page = document.querySelector('.layout-page');
        const boxes = [...page.querySelectorAll(':scope > :is(.layout-main, aside)')].map((c) => {
            const r = c.getBoundingClientRect(), pad = parseFloat(getComputedStyle(c).paddingLeft);
            const out = [...c.querySelectorAll('.block, .block *')].filter((e) => {
                if (e.closest('.visually-hidden, svg')) return false;
                const b = e.getBoundingClientRect();
                return b.width > 0 && (b.left < r.left + pad - 0.5 || b.right > r.right - pad + 0.5);
            });
            return { main: c.matches('.layout-main'), left: r.left + pad, right: r.right - pad, out: out.slice(0, 3).map((e) => String(e.className || e.tagName)) };
        }).sort((a, b) => a.left - b.left);
        return {
            widths: boxes.map((b) => Math.round(b.right - b.left)),
            gaps: boxes.slice(1).map((b, i) => Math.round(b.left - boxes[i].right)),
            out: boxes.flatMap((b) => b.out),
            sideways: document.documentElement.scrollWidth - document.documentElement.clientWidth,
        };
    })()`);
    const saved = (side) => js(`localStorage.getItem('una.column.${side}')`);
    const middle = (side) => js(`(() => { const r = document.querySelector('${EDGE}[data-at="${side}"]').getBoundingClientRect(); return [r.x + r.width / 2, Math.min(r.y + r.height / 2, innerHeight - 40)]; })()`);
    const mouse = (type, x, y, more = {}) => send('Input.dispatchMouseEvent', { type, x, y, ...more });
    /** Drags an edge `by` px sideways. */
    const drag = async (side, by) => {
        const [x, y] = await middle(side);
        await mouse('mouseMoved', x, y);
        await mouse('mousePressed', x, y, { button: 'left', buttons: 1, clickCount: 1 });
        for (const at of [x + by / 2, x + by]) await mouse('mouseMoved', at, y, { button: 'left', buttons: 1 });
        await mouse('mouseReleased', x + by, y, { button: 'left', clickCount: 1 });
        await sleep(60);
        return columns();
    };
    const forget = () => js(`['start', 'end'].forEach((s) => (localStorage.removeItem('una.column.' + s), document.documentElement.style.removeProperty('--column-' + s)))`);

    await viewport(1440, 900);
    // The longest title a row can have to cut short.
    const talk = await api('POST', '/discussions', { title: 'A discussion whose title is much too long for a narrow column, so it has to be cut short there', body_html: '<p>Its body.</p>' }, admin.token);
    try {
        const frames = [true, false].flatMap((bg) => [true, false].map((padding) => [bg, padding]));
        const left = await page('left', 'sidebar_left', [
            ...frames.map(([bg, padding]) => block('main', 'discussions.list', bg, padding, { limit: 2 })),
            block('side', 'discussions.categories', true, true),
            ...frames.map(([bg, padding]) => block('side', 'discussions.list', bg, padding, { limit: 2 })),
        ]);
        const right = await page('right', 'sidebar_right', [block('main', 'discussions.list', false, false, { limit: 2 }), block('side', 'discussions.list', false, false, { limit: 2 })]);
        const three = await page('three', 'three_columns', [
            block('left', 'discussions.categories', true, true),
            block('main', 'discussions.list', false, false, { limit: 2 }),
            block('right', 'discussions.list', false, false, { limit: 2 }),
        ]);

        await go(left);
        await forget();
        await drawn();
        const first = await columns();
        check(S, 'between two columns there is the page’s whole gap: no row’s highlight reaches into it, whatever frame its block has', first.gaps.join() === `${GAP}` && !first.out.length && first.widths[0] === 300, first);

        const wider = await drag('start', 80);
        check(S, 'a drag on the edge beside a column at the start sets its width, the main column takes the rest, and this browser keeps it', wider.widths[0] === 380 && wider.widths[1] === first.widths[1] - 80 && wider.gaps[0] === GAP && (await saved('start')) === '380', { wider, saved: await saved('start') });
        const widest = await drag('start', 600);
        const most = await js(`Number(document.querySelector('${EDGE}').getAttribute('aria-valuemax'))`);
        check(S, 'it stops at a share of the page, which its value says', widest.widths[0] === most && most > 380 && most <= 480 && widest.widths[1] > widest.widths[0], { widest, most });
        const least = await drag('start', -900);
        check(S, 'at 200 px it stops, and what is in it is cut short, not cut off', least.widths[0] === 200 && !least.out.length && least.sideways <= 0, least);

        await go(left);
        const early = await columns();
        await drawn();
        check(S, 'the width holds across a reload, before the edge has loaded', early.widths[0] === 200 && (await columns()).widths[0] === 200, early.widths);

        // Used the moment it comes, before the page has come to rest and been measured.
        await go(left);
        await forget();
        await js(`new Promise((done) => {
            const press = () => {
                const e = document.querySelector('${EDGE}');
                if (!e) return requestAnimationFrame(press);
                e.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true, cancelable: true }));
                e.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true, cancelable: true }));
                done(true);
            };
            press();
        })`);
        check(S, 'a key pressed as the edge appears moves it from where the column is', (await columns()).widths[0] === 332, (await columns()).widths);
        await js(`localStorage.setItem('una.column.start', '200')`);
        await go(left);
        await drawn();

        // Its keys, as a window splitter's; Enter and a double click give the column its own width back.
        await js(`document.querySelector('${EDGE}').focus()`);
        const steps = [];
        for (const k of ['ArrowRight', 'ArrowRight', 'ArrowLeft', 'End', 'Home', 'Enter']) {
            await key(k);
            steps.push((await columns()).widths[0]);
        }
        const named = await js(`(() => { const e = document.querySelector('${EDGE}'); return [e.getAttribute('role'), !!e.getAttribute('aria-label'), e.getAttribute('aria-valuenow')]; })()`);
        check(S, 'the arrow keys move the edge 16 px, End and Home go to its ends, Enter gives the column its own width back', steps.join() === [216, 232, 216, most, 200, 300].join() && (await saved('start')) === null && named.join() === 'separator,true,300', { steps, named });
        await drag('start', 60);
        const [x, y] = await middle('start');
        for (const clickCount of [1, 2]) {
            await mouse('mousePressed', x, y, { button: 'left', buttons: 1, clickCount });
            await mouse('mouseReleased', x, y, { button: 'left', clickCount });
        }
        await sleep(60);
        check(S, 'and so does a double click', (await columns()).widths[0] === 300 && (await saved('start')) === null, (await columns()).widths);

        // A width from a wide window, one out of range and one that is no number.
        await js(`localStorage.setItem('una.column.start', '480')`);
        await viewport(1024, 800);
        await go(left);
        const small = await columns();
        const others = [];
        for (const v of ['90', '9000', 'wide']) {
            await js(`localStorage.setItem('una.column.start', '${v}')`);
            await go(left);
            others.push((await columns()).widths[0]);
        }
        check(S, 'a width kept on a wide window leaves the main column the most room on a smaller one, and one out of range is not used', small.widths[1] > small.widths[0] && small.sideways <= 0 && others.join() === '300,300,300', { small, others });

        await viewport(1440, 900);
        await go(right);
        await forget();
        await drawn();
        const end = await columns();
        const narrower = await drag('end', 50);
        check(S, 'the edge of a column at the end works the other way round, and has a width of its own', end.gaps.join() === `${GAP}` && !end.out.length && end.widths[1] === 300 && narrower.widths[1] === 250 && (await saved('end')) === '250' && (await saved('start')) === null, { end, narrower });
        await go(three);
        await drawn(2);
        const both = await drag('start', 40);
        const names = await js(`[...document.querySelectorAll('${EDGE}')].map((e) => e.getAttribute('aria-label'))`);
        check(S, 'three columns have an edge each side, named apart, 16 px between them, and the end’s width is every page’s', new Set(names).size === 2 && both.widths[0] === 300 && both.widths[2] === 250 && both.gaps.join() === `${GAP},${GAP}` && !both.out.length, { both, names });

        // One under another there is nothing to resize, and the width isn't used.
        await viewport(900, 800);
        await go(left);
        await until(`document.querySelectorAll('.discussion-row').length > 0`, 8000);
        const stacked = await js(`[[...document.querySelectorAll('${EDGE}')].every((e) => !e.offsetParent), getComputedStyle(document.querySelector('.layout-page')).gridTemplateColumns.split(' ').length]`);
        check(S, 'one under another, the columns have no edge and the page is one column', stacked[0] && stacked[1] === 1, stacked);
    } finally {
        await forget();
        await viewport(1280, 800);
        await confirmed(admin);
        for (const id of made) await api('DELETE', `/admin/layout/pages/${id}`, undefined, admin.token);
        await api('DELETE', `/discussions/${talk.id}`, undefined, admin.token);
    }
}
