// The hover highlight every menu and tab bar shares (web/src/app/glider.ts; docs/web-controls.md, "One highlight follows
// the pointer"), under a real pointer. Run by scripts/e2e.mjs in the owner's session; `E2E_ONLY=hover` runs it alone.
// This highlight was lost twice to changes to what a press looks like. It makes nothing and changes nothing on the site.
//
// `look` samples every frame, so a flash shorter than a check's own steps still counts.

/** Runs the checks. `staff`: the session may change the site's menus, so a section's tabs get their own menus. */
export async function hoverChecks({ js, until, go, check, send, sleep, key, clickOn, staff }) {
    const S = 'hover';
    await go('/discussions');
    await until(`document.documentElement.dataset.ready !== undefined && document.querySelectorAll('.categories-nav a').length >= 3`, 8000);
    // Crossing the rows quickly, it fades in once and slides from one to the next, and no row lights a fill of its own.
    const mouse = (x, y) => send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y });
    const middles = (rows) => js(`[...document.querySelectorAll('${rows}')].filter((r) => !r.hasAttribute('aria-current') && r.getClientRects().length).slice(0, 4).map((r) => { const b = r.getBoundingClientRect(); return [b.x + b.width / 2, b.y + b.height / 2]; })`);
    const sweep = async (rows) => {
        await until(`document.querySelectorAll('${rows}').length >= 3`, 8000);
        const at = await middles(rows);
        await mouse(700, 2);
        await sleep(300);
        await js(`(() => {
            const rows = [...document.querySelectorAll('${rows}')].filter((r) => !r.hasAttribute('aria-current'));
            const host = rows[0].closest('.u-tabs, .u-menu');
            const w = (window.__sweep = { own: new Set(), lit: [], host, on: true });
            (function look() {
                w.own.add(rows.map((r) => getComputedStyle(r).backgroundColor).join());
                w.lit.push(Number(getComputedStyle(host, '::before').opacity) * (host.dataset.glider ? 1 : 0));
                if (w.on) requestAnimationFrame(look);
            })();
        })()`);
        for (const i of [0, 1, 2, 1, 0, 1, 2]) {
            const [x, y] = at[Math.min(i, at.length - 1)];
            await mouse(x, y);
            await sleep(45);
        }
        await sleep(400);
        const seen = await js(`(() => {
            const w = window.__sweep;
            w.on = false;
            const [x, y] = ${JSON.stringify(at[Math.min(2, at.length - 1)])};
            const r = document.elementFromPoint(x, y).closest('a').getBoundingClientRect();
            const h = w.host.getBoundingClientRect();
            const s = getComputedStyle(w.host, '::before');
            const [dx, dy] = s.translate.split(' ').map(parseFloat);
            return {
                fills: w.own.size, frames: w.lit.length, end: w.lit.at(-1),
                dips: w.lit.filter((o, i) => i && o < w.lit[i - 1] - 0.01).length,
                off: [dx + h.x + w.host.clientLeft - w.host.scrollLeft - r.x, (dy || 0) + h.y + w.host.clientTop - w.host.scrollTop - r.y, parseFloat(s.width) - r.width].map((n) => Math.round(n)),
            };
        })()`);
        await mouse(700, 2);
        await sleep(300);
        return { ...seen, left: await js(`getComputedStyle(window.__sweep.host, '::before').opacity`) };
    };
    const swept = { categories: await sweep('.categories-nav a'), tabs: await sweep('.page-head-tabs a'), sidebar: await sweep('.rail-items a') };
    check(
        S,
        "crossing the categories, a section's tabs and the sidebar quickly slides one highlight from row to row, lit from the first to the last, and no row fades a fill of its own",
        Object.values(swept).every((s) => s.fills === 1 && s.dips === 0 && s.end === 1 && s.left === '0' && s.off.every((n) => Math.abs(n) <= 1)),
        swept,
    );
    // Reloaded with the pointer over a row: once lit it stays lit while the app takes over the server's page, whose
    // rows are there all along, and the page never goes blank between the two.
    // A section's tabs get menus of their own once the code for them is here: that draws no tab again either.
    const stays = async (rows, then) => {
        const [[x, y]] = await middles(rows);
        const { result: watch } = await send('Page.addScriptToEvaluateOnNewDocument', {
            source: `(() => {
                const w = (window.__stays = { lit: [], gone: 0, drawn: new Set() });
                let there = false;
                (function look() {
                    const row = document.querySelector('${rows}');
                    if (row) {
                        there = true;
                        w.drawn.add(row);
                        const host = row.closest('.u-tabs, .u-menu');
                        w.lit.push(host.dataset.glider ? Number(getComputedStyle(host, '::before').opacity) : 0);
                    } else if (there) w.gone++;
                    requestAnimationFrame(look);
                })();
            })()`,
        });
        await send('Network.emulateNetworkConditions', { offline: false, latency: 120, downloadThroughput: -1, uploadThroughput: -1 });
        // Slow enough that a page cleared before its next one can be drawn shows as frames without the rows.
        await send('Emulation.setCPUThrottlingRate', { rate: 4 });
        await send('Page.reload');
        // The pointer moves over the row until it is lit, on a busy machine too, and then rests: what comes after must keep it lit.
        const lit = () => js(`!!window.__stays?.lit.some((o) => o > 0)`).catch(() => false);
        for (let i = 0; i < 60 || (i < 400 && !(await lit())); i++) {
            await mouse(x + (i % 2), y);
            await sleep(25);
        }
        await until(`document.documentElement.dataset.ready !== undefined`, 8000);
        if (then) await until(then, 12000);
        await sleep(1500);
        await send('Emulation.setCPUThrottlingRate', { rate: 1 });
        await send('Network.emulateNetworkConditions', { offline: false, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
        await send('Page.removeScriptToEvaluateOnNewDocument', { identifier: watch.identifier });
        return js(`(() => { const w = window.__stays; return { then: ${then ?? true}, frames: w.lit.length, drawn: w.drawn.size, gone: w.gone, end: w.lit.at(-1), dips: w.lit.filter((o, i) => i && o < w.lit[i - 1] - 0.01).length }; })()`);
    };
    const stayed = {
        categories: await stays('.categories-nav a'),
        tabs: await stays('.page-head-tabs a', staff ? `!!document.querySelector('.page-head-tabs a[data-menu]')` : undefined),
        sidebar: await stays('.rail-items a'),
    };
    check(
        S,
        'a page reloaded under the pointer lights the row there once: it stays lit as the app takes over, no row drawn more than it has to and no frame without them',
        // The server's rows, then the app's; the sidebar is the app's alone.
        Object.entries(stayed).every(([list, s]) => s.then && s.end === 1 && s.dips === 0 && s.gone === 0 && s.drawn === (list === 'sidebar' ? 1 : 2)),
        stayed,
    );
    await mouse(700, 2);
    // Back at a tab left for a while, the menus are asked for again; the same ones draw nothing anew.
    const returned = await js(`(async () => {
        const rows = [...document.querySelectorAll('.rail-items a, .rail-foot > *')];
        const now = Date.now;
        Date.now = () => now() + 120000;
        const asked = performance.getEntriesByType('resource').filter((r) => r.name.includes('/layout/navigation')).length;
        document.dispatchEvent(new Event('visibilitychange'));
        await new Promise((r) => setTimeout(r, 1200));
        Date.now = now;
        return { rows: rows.length, kept: rows.filter((r) => r.isConnected).length, asked: performance.getEntriesByType('resource').filter((r) => r.name.includes('/layout/navigation')).length - asked };
    })()`);
    check(S, "coming back to the browser's tab asks for the menus again and keeps the sidebar's rows", returned.rows > 3 && returned.kept === returned.rows && returned.asked === 1, returned);

    // The discussions' categories menu: choosing one crossfades the rows' fills in place, as the sidebar does, with no
    // pill sliding to it (blocks/categories.tsx). The row left fades out once, and no row's icon is drawn again.
    await until(`document.querySelectorAll('.categories-nav .categories-item').length >= 3`, 8000);
    const cats = await js(`(async () => {
        const sleep = (t) => new Promise((r) => setTimeout(r, t));
        const nav = document.querySelector('.categories-nav');
        const rows = () => [...nav.querySelectorAll('.categories-item')];
        const fills = () => rows().map((r) => getComputedStyle(r).backgroundColor);
        const was = rows().findIndex((r) => r.getAttribute('aria-current') === 'page');
        const to = was === 1 ? 2 : 1;
        const target = rows()[to];
        const icons = [...nav.querySelectorAll('svg > *')];
        const alpha = (c) => (c.startsWith('rgb(') ? 1 : parseFloat(c.split(/[,/ ]+/).at(-1)));
        const left = [];
        let looking = was >= 0;
        const look = () => {
            if (!looking) return;
            left.push(alpha(getComputedStyle(rows()[was]).backgroundColor));
            requestAnimationFrame(look);
        };
        target.click();
        look();
        await sleep(70);
        const mid = fills();
        await sleep(700);
        const end = fills();
        looking = false;
        return {
            was, to, mid, end,
            current: rows().findIndex((r) => r.getAttribute('aria-current') === 'page'),
            same: document.querySelector('.categories-nav') === nav && rows()[to] === target,
            slides: !!nav.querySelector('.nav-indicator'),
            icons: icons.length > 0 && icons.every((i) => i.isConnected),
            relit: left.filter((a, i) => i > 0 && a > left[i - 1] + 0.001).length,
            moves: getComputedStyle(target).transition,
        };
    })()`);
    const clear = 'rgba(0, 0, 0, 0)';
    check(
        S,
        "choosing a discussions category crossfades the rows' fills in place, with no sliding pill: the one left fades out once, and no icon is drawn again",
        cats && !cats.slides && cats.icons && cats.relit === 0 && cats.same && cats.current === cats.to && /background 0\.2s/.test(cats.moves) &&
            cats.end[cats.to] !== clear && cats.mid[cats.to] !== clear && cats.mid[cats.to] !== cats.end[cats.to] &&
            cats.was >= 0 && cats.mid[cats.was] !== clear && cats.end[cats.was] === clear,
        cats,
    );

    // The rows keep the highlight as their list changes size under it (the sidebar folds, a header turns compact).
    await until(`document.querySelectorAll('.categories-nav a').length >= 3`, 8000);
    const [row] = await middles('.categories-nav a');
    await mouse(row[0] - 60, row[1]);
    await sleep(300);
    const resized = await js(`(async () => {
        const nav = document.querySelector('.categories-nav');
        const row = document.elementFromPoint(${row[0] - 60}, ${row[1]}).closest('a');
        const off = () => {
            const [r, h, s] = [row.getBoundingClientRect(), nav.getBoundingClientRect(), getComputedStyle(nav, '::before')];
            const [dx, dy = 0] = s.translate.split(' ').map(parseFloat);
            return Math.round(Math.abs(dx + h.x + nav.clientLeft - r.x) + Math.abs(dy + h.y + nav.clientTop - nav.scrollTop - r.y) + Math.abs(parseFloat(s.width) - r.width));
        };
        const frame = () => new Promise((r) => requestAnimationFrame(r));
        const [before, was] = [off(), row.offsetWidth];
        nav.style.width = nav.offsetWidth - 40 + 'px';
        await frame();
        await frame();
        await frame();
        const after = off();
        const narrower = was - row.offsetWidth;
        nav.style.removeProperty('width');
        return { before, after, narrower, lit: nav.dataset.glider };
    })()`);
    check(S, 'a list that changes size under the pointer keeps its highlight on the row, at once', resized.before <= 1 && resized.after <= 1 && resized.narrower > 20 && resized.lit === 'on', resized);

    // In the account's menu it lights the rows, and leaves the profile at the top, which has a fill of its own.
    await clickOn('.rail-foot [data-ui="menu-trigger"]');
    await until(`document.querySelector('.ui-menu [data-ui="account-profile"]') && document.querySelector('.ui-menu .ui-menu-item:not([data-no-glider])')`, 8000);
    await sleep(400);
    const lit = async (q) => {
        const [x, y] = await js(`(() => { const r = document.querySelector('${q}').getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
        await mouse(x, y);
        await sleep(350);
        return js(`Number(getComputedStyle(document.querySelector('.ui-menu'), '::before').opacity)`);
    };
    const account = { row: await lit('.ui-menu .ui-menu-item:not([data-no-glider])'), profile: await lit('.ui-menu [data-ui="account-profile"]') };
    check(S, "the account's menu lights its rows, and not the profile above them", account.row === 1 && account.profile === 0, account);
    await key('Escape');
    await until(`!document.querySelector('.ui-menu')`, 4000);
    await mouse(700, 2);
}
