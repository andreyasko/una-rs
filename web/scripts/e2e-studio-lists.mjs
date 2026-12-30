// The browser checks of Studio's lists that a seeded site has too few rows for, run by scripts/e2e.mjs in `studio-tools`
// with its tools (`t`), on the screens it has open. una-rs's answers are stood in for (DevTools' Fetch), so nothing here
// is written:
//
// - Jobs: Forget selected asks first, with how many go; Cancel sends nothing and keeps the rows picked, and Forget sends
//   a DELETE for each; when one of them fails the question closes, the failure is said and the list is asked for again.
// - Agents, Oversight: a slow answer for the approvals' filter left doesn't replace the rows of the one chosen; approvals
//   and rules have more than a page, and Show more adds the next.

/** Answers what the patterns match with `act(paused)`; returns how to stop. */
const interceptor = ({ alone, send }) => async (patterns, act) => {
    const restore = alone('Fetch.requestPaused', act);
    await send('Fetch.enable', { patterns: patterns.map((urlPattern) => ({ urlPattern })) });
    return async () => {
        await send('Fetch.disable');
        restore();
    };
};

const answering = (send) => ({
    goOn: (p) => void send('Fetch.continueRequest', { requestId: p.requestId }),
    answer: (p, status, body) =>
        void send('Fetch.fulfillRequest', {
            requestId: p.requestId,
            responseCode: status,
            responseHeaders: [{ name: 'content-type', value: status < 400 ? 'application/json' : 'application/problem+json' }],
            ...(body === undefined ? {} : { body: Buffer.from(JSON.stringify(body)).toString('base64') }),
        }),
});

const AT = '2026-12-01T10:00:00Z';
const job = (n) => ({ id: `90000000000000000${n}`, kind: `e2e.stand_in_${n}`, status: 'dead', attempts: 3, max_attempts: 3, run_at: AT, created_at: AT, updated_at: AT, debounce_run_at: null, unique_key: null, locked_by: null, locked_until: null, last_error: 'stood in' });

/** On Studio > Jobs, its queue shown. */
export async function forgetSelectedChecks(t) {
    const { js, until, clickOn, check, ui, send } = t;
    const s = 'studio-tools';
    const { goOn, answer } = answering(send);
    const rows = () => js(`document.querySelectorAll('[data-ui="job-row"]').length`);
    const settled = `!${ui('jobs-refresh')}?.hasAttribute('aria-disabled')`;
    const closed = `!document.querySelector('[data-ui="prompt"], .ui-backdrop')`;
    let jobs = [job(1), job(2), job(3)];
    let refused = null;
    const deleted = [];
    const stop = await interceptor(t)(['*/api/v1/admin/jobs*'], (p) => {
        const path = new URL(p.request.url).pathname;
        const id = path.split('/').at(-1);
        if (p.request.method === 'GET' && path.endsWith('/admin/jobs')) return answer(p, 200, { items: jobs, next_cursor: null });
        if (p.request.method !== 'DELETE') return goOn(p);
        deleted.push(id);
        if (id === refused) return answer(p, 404, { type: 'about:blank', title: 'Not Found', status: 404, code: 'not_found' });
        jobs = jobs.filter((j) => j.id !== id);
        return answer(p, 204);
    });
    const relist = async () => {
        await until(settled, 5000);
        await clickOn('[data-ui="jobs-refresh"]');
        await until(`document.querySelectorAll('[data-ui="job-row"][data-kind^="e2e.stand_in"]').length === 3`, 8000);
    };
    try {
        await relist();
        for (const n of [1, 2]) await clickOn(`[data-ui="job-row"][data-kind="e2e.stand_in_${n}"] .manage-check`);
        await clickOn('[data-ui="jobs-bulk-forget"]');
        const asked = await until(ui('jobs-forget-confirm'), 5000);
        const said = await js(`document.querySelector('[data-ui="prompt"]')?.textContent ?? ''`);
        check(s, 'Forget selected asks first, with how many jobs go, and sends nothing yet', asked && /\b2 jobs\b/.test(said) && deleted.length === 0, { said, deleted });

        await clickOn('[data-ui="jobs-forget-confirm"] .actions button[type="button"]');
        // As it fades, or gone already.
        const fading = await js(`document.querySelector('[data-ui="prompt"]')?.textContent ?? null`);
        check(s, 'the question says the same while it fades out', fading === null || fading === said, { fading, said });
        await until(closed, 5000);
        const kept = await js(`document.querySelectorAll('[data-ui="job-row"][data-selected="true"]').length`);
        check(s, 'Cancel forgets none of them and keeps the rows picked', deleted.length === 0 && kept === 2 && (await rows()) === 3, { deleted, kept });

        await clickOn('[data-ui="jobs-bulk-forget"]');
        await until(ui('jobs-forget-confirm'), 5000);
        await clickOn('[data-ui="jobs-forget-confirm-submit"]');
        const gone = await until(`${closed} && document.querySelectorAll('[data-ui="job-row"]').length === 1`, 8000);
        check(s, 'Forget sends one request for each job picked, and the list is asked for again', gone && [...deleted].sort().join() === [job(1).id, job(2).id].join(), { deleted, left: await rows() });

        jobs = [job(1), job(2), job(3)];
        refused = job(2).id;
        await relist();
        await clickOn('[data-ui="jobs"] thead .manage-check');
        await clickOn('[data-ui="jobs-bulk-forget"]');
        await until(ui('jobs-forget-confirm'), 5000);
        await clickOn('[data-ui="jobs-forget-confirm-submit"]');
        const told = await until(`${closed} && ${ui('jobs-action-error')} && document.querySelectorAll('[data-ui="job-row"]').length === 1`, 8000);
        check(s, 'When one of them fails the question closes, the failure is said and the rows are those left', told, { left: await rows(), error: await js(`${ui('jobs-action-error')}?.textContent ?? null`) });

        // A queued job of a workflow takes the workflow with it; a dead one's has failed already.
        refused = null;
        const workflow = { kind: 'kernel.workflow_run' };
        jobs = [job(1), { ...job(2), ...workflow, status: 'queued' }, { ...job(3), ...workflow }];
        const row = (n) => `[data-ui="job-row"][data-kind="${jobs[n - 1].kind}"][data-status="${jobs[n - 1].status}"]`;
        const question = async (open) => {
            await open();
            await until(ui('jobs-forget-confirm'), 5000);
            const text = await js(`document.querySelector('[data-ui="prompt"]')?.textContent ?? ''`);
            await clickOn('[data-ui="jobs-forget-confirm"] .actions button[type="button"]');
            await until(closed, 5000);
            return text;
        };
        await until(settled, 5000);
        await clickOn('[data-ui="jobs-refresh"]');
        await until(`document.querySelectorAll('[data-ui="job-row"][data-kind="kernel.workflow_run"]').length === 2`, 8000);
        const one = [];
        for (const n of [1, 2, 3]) one.push(await question(() => clickOn(`${row(n)} [data-ui="job-forget"]`)));
        const says = (text) => /\bworkflows? .*cancelled too/i.test(text);
        const lost = (text) => /failed workflow can.t be retried/i.test(text);
        check(s, "Forgetting a dead workflow job says its workflow can't be retried, and a queued one's or another kind's doesn't", !lost(one[0]) && !lost(one[1]) && lost(one[2]), one);
        check(s, "Forgetting a queued workflow job says its workflow is cancelled, and a dead one's or another kind's doesn't", !says(one[0]) && says(one[1]) && !says(one[2]), one);
        const picked = [];
        for (const pick of [[1, 3], [1, 2, 3]]) {
            for (const n of pick) await clickOn(`${row(n)} .manage-check`);
            picked.push(await question(() => clickOn('[data-ui="jobs-bulk-forget"]')));
            for (const n of pick) await clickOn(`${row(n)} .manage-check`);
        }
        check(s, 'and so does forgetting a selection that has one', !says(picked[0]) && says(picked[1]) && picked.every(lost), picked);
    } finally {
        await stop();
    }
    await until(settled, 5000);
    await clickOn('[data-ui="jobs-refresh"]');
    await until(`${settled} && !document.querySelector('[data-ui="job-row"][data-kind^="e2e.stand_in"]')`, 8000);
}

const approval = (n, status) => ({ id: `91000000000000000${n}`, run_id: '920000000000000001', agent_id: '930000000000000001', agent_name: `Stand-in ${n}`, tool_name: 'e2e_tool', severity: 'low', input_json: '{}', rehearsal_summary: null, digest: 'd'.repeat(64), status, created_at: AT, decided_by: null, decision_note: null, decided_at: null, run_error: null });
const rule = (n) => ({ id: `94000000000000000${n}`, name: `Stand-in rule ${n}`, mode: 'advisory', kind: 'advisory', config_json: '{}', guidance: 'stood in', enabled: true, created_at: AT, updated_at: AT, created_by: null });

/** On Studio > Agents > Oversight; leaves it on the pending approvals, as it opens. */
export async function oversightListChecks(t) {
    const { js, until, clickOn, pick, check, send, sleep, reports } = t;
    const s = 'studio-tools';
    const { goOn, answer } = answering(send);

    // Settings saved elsewhere have every open page ask `/me` again (app/realtime.ts), and here its answer changes: the
    // open tab stays as drawn all the same, or a menu just opened, and what was typed, would go with it.
    const filter = '[data-ui="oversight-approval-filter"]';
    const popup = `document.querySelector('[data-ui="select-popup"]:popover-open')`;
    const asked = `performance.getEntriesByType('resource').some((e) => e.name.endsWith('/api/v1/me'))`;
    await js(`(() => { document.querySelector('[data-ui="agents-oversight"]').__kept = true; performance.clearResourceTimings(); })()`);
    await clickOn(`${filter} [data-ui="select-trigger"]`);
    const opens = await until(popup, 5000);
    let after;
    try {
        await reports(false);
        const again = await until(asked, 8000);
        await sleep(500);
        after = { opens, again, ...(await js(`({ kept: document.querySelector('[data-ui="agents-oversight"]')?.__kept === true, open: !!${popup} })`)) };
    } finally {
        await reports(true);
    }
    check(s, 'settings saved elsewhere leave the open tab of Agents as it was drawn, and a menu open in it', Object.values(after).every(Boolean), after);
    if (after.open) await pick(filter, 'pending', { opened: true });

    const names = (row) => js(`[...document.querySelectorAll('[data-ui="${row}"] strong')].map((e) => e.textContent)`);
    const showing = (row, want) => until(`[...document.querySelectorAll('[data-ui="${row}"] strong')].map((e) => e.textContent).join() === ${JSON.stringify(want.join())}`, 8000);
    let held = null;
    const stop = await interceptor(t)(['*/api/v1/admin/agents/approvals*', '*/api/v1/admin/agents/rules*'], (p) => {
        const at = new URL(p.request.url);
        const cursor = at.searchParams.get('cursor');
        if (p.request.method !== 'GET') return goOn(p);
        if (at.pathname.endsWith('/rules')) return answer(p, 200, cursor === 'rules-2' ? { items: [rule(2)], next_cursor: null } : { items: [rule(1)], next_cursor: 'rules-2' });
        if (at.searchParams.get('status') === 'pending') return void (held ??= p);
        return answer(p, 200, cursor === 'approvals-2' ? { items: [approval(3, 'rejected')], next_cursor: null } : { items: [approval(2, 'rejected')], next_cursor: 'approvals-2' });
    });
    try {
        await clickOn('[data-ui="oversight-refresh"]');
        for (let i = 0; i < 200 && !held; i++) await sleep(25);
        await pick('[data-ui="oversight-approval-filter"]', 'rejected');
        const chosen = await showing('agent-approval-row', ['Stand-in 2']);
        if (held) answer(held, 200, { items: [approval(1, 'pending')], next_cursor: null });
        await sleep(500);
        const rows = await names('agent-approval-row');
        check(s, "A slow answer for the approvals' filter left doesn't replace the rows of the one chosen", !!held && chosen && rows.join() === 'Stand-in 2', { held: !!held, rows });

        await clickOn('[data-ui="oversight-approvals-more"]');
        const approvals = await showing('agent-approval-row', ['Stand-in 2', 'Stand-in 3']);
        await clickOn('[data-ui="oversight-rules-more"]');
        const rules = await showing('agent-rule-row', ['Stand-in rule 1', 'Stand-in rule 2']);
        const left = await js(`document.querySelectorAll('[data-ui="oversight-approvals-more"], [data-ui="oversight-rules-more"]').length`);
        check(s, 'Show more adds the next page of approvals and of rules, and goes once there is no more', approvals && rules && left === 0, { approvals: await names('agent-approval-row'), rules: await names('agent-rule-row'), left });
    } finally {
        await stop();
    }
    await pick('[data-ui="oversight-approval-filter"]', 'pending');
    await clickOn('[data-ui="oversight-refresh"]');
    await until(`![...document.querySelectorAll('[data-ui="agent-approval-row"] strong, [data-ui="agent-rule-row"] strong')].some((e) => e.textContent.startsWith('Stand-in'))`, 8000);
}
