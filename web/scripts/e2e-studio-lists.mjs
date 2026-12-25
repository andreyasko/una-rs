// The browser checks of Studio's lists that a seeded site has too few rows for, run by scripts/e2e.mjs in `studio-tools`
// with its tools (`t`), on the screens it has open. una-rs's answers are stood in for (DevTools' Fetch), so nothing here
// is written:
//
// - Jobs: Forget selected asks first, with how many go; Cancel sends nothing and keeps the rows picked, and Forget sends
//   a DELETE for each; when one of them fails the question closes, the failure is said and the list is asked for again.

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
    } finally {
        await stop();
    }
    await until(settled, 5000);
    await clickOn('[data-ui="jobs-refresh"]');
    await until(`${settled} && !document.querySelector('[data-ui="job-row"][data-kind^="e2e.stand_in"]')`, 8000);
}
