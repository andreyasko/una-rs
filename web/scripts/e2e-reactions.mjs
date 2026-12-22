// The reactions' overlay and the bar's writes by every kind of pointer and by keyboard (docs/web-controls.md, "An
// item's actions"), run by scripts/e2e-compose.mjs on an item's page it has open, whose reaction `me` has given as love:
// a finger's lift that presses nothing, a mouse beside a keyboard, a pen, focus left where it was, and several picks
// while the first is still on its way.

/** Runs the checks on the item's page. `h` has what e2e-compose.mjs made: its helpers and the bar's selectors. */
export async function reactionChecks({ js, until, key, clickOn, check, sleep }, h) {
    const s = 'compose';
    const { react, picker, item, middle, mouse, touch, away, idle, q, intercept, go_on, social } = h;
    const kind = () => js(`${q(react)}.dataset.kind`);
    const open = () => js(`!!${picker}`);
    const inBar = `document.activeElement?.closest('[data-ui="react-kinds"]')`;
    const blur = () => js(`document.activeElement?.blur()`);
    await mouse('mouseMoved', away);
    const at = await middle(react);
    /** An empty spot of the page's own: nothing that reacts to a press, not the bar's, and not the sidebar, whose edge a finger near it folds. */
    const empty = await js(`(() => { for (let y = innerHeight - 20; y > 60; y -= 20) for (let x = 4; x < innerWidth; x += 40) { const e = document.elementFromPoint(x, y); if (e?.closest('main') && !e.closest('a, button, input, textarea, label, summary, [role], [data-ui="item-bar"], [data-ui="react-kinds"]')) return [x, y]; } return [4, 4]; })()`);

    // ---------- A finger ----------
    await touch('touchStart', at);
    await until(picker, 3000);
    await touch('touchEnd');
    await sleep(400);
    await touch('touchStart', empty);
    await touch('touchEnd');
    const tapped = await until(`!${picker}`, 3000);
    check(s, 'opened by a long press, a tap outside closes them and changes nothing', tapped && (await kind()) === 'love', { tapped, kind: await kind(), empty });

    const lifts = {};
    for (const how of ['slid off', 'cancelled']) {
        await touch('touchStart', at);
        await until(picker, 3000);
        if (how === 'slid off') {
            await touch('touchMove', [at[0], at[1] + 80]);
            await touch('touchEnd');
        } else await touch('touchCancel');
        await sleep(400);
        await key('Escape');
        const closed = await until(`!${picker}`, 3000);
        const before = await kind();
        await js(`${q(react)}.focus()`);
        await key('Enter');
        const taken = await until(`${q(react)}.getAttribute('aria-pressed') === ${JSON.stringify(before ? 'false' : 'true')}`, 4000);
        await idle();
        lifts[how] = { closed, before, taken };
    }
    check(s, 'a long press slid off the button, or cancelled, leaves no press swallowed: Escape closes them and the next Enter reacts', Object.values(lifts).every((l) => l.closed && l.taken), lifts);

    // ---------- A mouse, with and without the keyboard ----------
    await blur();
    await mouse('mouseMoved', at);
    await until(picker, 3000);
    await mouse('mouseMoved', away);
    await until(`!${picker}`, 3000);
    await sleep(300);
    const left = await js(`document.activeElement === document.body`);
    check(s, 'opened and closed by a pointer passing, they leave focus alone', left);

    await js(`${q(react)}.focus()`);
    await key('ArrowDown');
    await until(inBar, 4000);
    await mouse('mouseMoved', at);
    await sleep(700);
    await mouse('mouseMoved', away);
    await sleep(500);
    const kept = await js(`!!${picker} && !!${inBar}`);
    await key('Escape');
    await until(`!${picker}`, 3000);
    const home = await js(`document.activeElement === ${q(react)}`);
    check(s, 'opened by the keyboard, a mouse coming and going neither closes them nor takes focus', kept && home, { kept, home });

    await mouse('mouseMoved', at);
    await until(picker, 3000);
    const outside = await js(`document.activeElement === ${q(react)}`);
    await key('ArrowDown');
    const entered = await until(`${inBar} && document.activeElement.tabIndex === 0`, 3000);
    const from = await js(`document.activeElement?.dataset.kind`);
    await key('ArrowRight');
    const to = await js(`document.activeElement?.dataset.kind`);
    check(s, 'opened by a pointer, an arrow key moves focus into them', outside && entered && !!to && from !== to, { outside, entered, from, to });
    await key('Escape');
    await until(`!${picker}`, 3000);
    await mouse('mouseMoved', away);
    await sleep(400);

    // ---------- A pen, held as a finger is ----------
    const given = await kind();
    const pen = { button: 'left', clickCount: 1, pointerType: 'pen' };
    await mouse('mousePressed', at, pen);
    await sleep(700);
    const held = await open();
    await mouse('mouseReleased', at, pen);
    await sleep(500);
    check(s, 'a pen held on the button opens them, and its lift presses nothing', held && (await open()) && (await kind()) === given, { held, open: await open(), given, kind: await kind() });
    await key('Escape');
    await until(`!${picker}`, 3000);
    await mouse('mouseMoved', away);

    // ---------- Several picks while the first is on its way ----------
    if (await kind()) {
        await js(`${q(react)}.focus()`);
        await key('Enter');
        await until(`${q(react)}.getAttribute('aria-pressed') === 'false'`, 4000);
        await idle();
    }
    const puts = [];
    let hold = null;
    const stop = await intercept([{ urlPattern: `*/api/v1/content/${item}/reaction` }], (p) => {
        puts.push(JSON.parse(p.request.postData ?? '{}').reaction ?? p.request.method);
        if (puts.length === 1) hold = p;
        else go_on(p);
    });
    const pick = async (name) => {
        await js(`${q(react)}.focus()`);
        await key('ArrowDown');
        await until(inBar, 4000);
        await clickOn(`[data-ui="react-kinds"] [data-kind="${name}"]`);
        await until(`${q(react)}.dataset.kind === '${name}' && !${picker}`, 4000);
    };
    await js(`${q(react)}.focus()`);
    await key('Enter');
    await until(`${q(react)}.getAttribute('aria-pressed') === 'true'`, 4000);
    await pick('love');
    await pick('wow');
    const during = { ...(await js(`({ kind: ${q(react)}.dataset.kind, busy: ${q(react)}.getAttribute('aria-busy'), disabled: ${q(react)}.getAttribute('aria-disabled') })`)), asked: puts.length };
    go_on(hold);
    await idle();
    await stop();
    const last = (await social()).mine.reaction;
    check(s, 'reactions picked while one is on its way show at once and wait for it; the last is the one that is sent', during.kind === 'wow' && during.busy === 'true' && during.disabled === null && during.asked === 1 && puts.length === 2 && last === 'wow', { ...during, puts, last });
    await mouse('mouseMoved', away);
    await pick('love');
    await idle();
    await mouse('mouseMoved', away);
}
