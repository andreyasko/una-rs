// The sync core in a Web Worker (docs/stage5-spike.md): the wasm glue is loaded, the store opened on OPFS, and the
// page asks by messages. The worker fetches what it applies itself, as it would fetch POST /sync: the answer never
// crosses postMessage. Not part of the app.
let store;
let wasm;
const now = () => performance.now();

async function boot(variant) {
    const t0 = now();
    const glue = await import(`./pkg/${variant}/sync.js`);
    const t1 = now();
    wasm = await glue.default({ module_or_path: `./pkg/${variant}/sync_bg.wasm` });
    const t2 = now();
    store = await glue.SyncStore.open('spike.db', '7');
    const t3 = now();
    return { import_ms: t1 - t0, init_ms: t2 - t1, open_ms: t3 - t2, memory: wasm.memory.buffer.byteLength };
}

async function scenario() {
    const out = {};
    const page = await (await fetch('../data/page.json')).text();
    let t = now();
    out.keep = store.keep('home', page, true);
    out.keep_ms = now() - t;

    t = now();
    const request = store.request();
    out.request_ms = now() - t;
    out.request_bytes = request.length;
    out.holds = JSON.parse(request).holds.length;

    const answer = await (await fetch('../data/answer.json')).text();
    out.answer_bytes = answer.length;
    t = now();
    const applied = JSON.parse(store.apply(answer));
    out.apply_ms = now() - t;
    out.applied = { changed: applied.changed.length, gone: applied.gone.length, added: applied.lists.home?.added.length ?? 0 };

    t = now();
    const first = store.list('home', 50);
    out.list_ms = now() - t;
    out.list_bytes = first.length;

    t = now();
    for (let i = 0; i < 100; i++) store.enqueue(JSON.stringify({ method: 'POST', path: `/content/${i}/reactions`, body: '{"reaction":"like"}', key: crypto.randomUUID() }), Date.now());
    let sent = 0;
    // Queued, then sent: each settle takes the next in its own transaction (5.3), two commits a write.
    let w = store.nextWrite(Date.now(), 's');
    for (; w; sent++) w = JSON.parse(store.settleThenNext((typeof w === 'string' ? JSON.parse(w) : w).seq, JSON.stringify({ status: 201 }), Date.now(), 's')).next;
    out.outbox_ms = now() - t;
    out.outbox_sent = sent;
    // Sent at once as each is made, as online: the enqueue takes it, the settle lets it go.
    t = now();
    for (let i = 0; i < 100; i++) {
        const r = JSON.parse(store.enqueueThenNext(JSON.stringify({ method: 'POST', path: `/content/${i}/comments`, body: '{}', key: crypto.randomUUID() }), Date.now(), 's'));
        if (r.next) store.settleThenNext(r.next.seq, JSON.stringify({ status: 201 }), Date.now(), 's');
    }
    out.outbox_online_ms = now() - t;
    out.memory = wasm.memory.buffer.byteLength;
    return out;
}

// What the gate checks before SQLite does (docs/stage5-spike.md, "The browser gate"): an OPFS file opened with a
// sync access handle in this worker, written, flushed, read back and removed.
async function probe() {
    const out = { opfs: typeof navigator.storage?.getDirectory === 'function' };
    if (!out.opfs) return out;
    const root = await navigator.storage.getDirectory();
    const file = await root.getFileHandle('gate-probe.bin', { create: true });
    out.sync_handles = typeof file.createSyncAccessHandle === 'function';
    if (out.sync_handles) {
        const handle = await file.createSyncAccessHandle();
        const wrote = handle.write(new Uint8Array([1, 2, 3, 4]), { at: 0 });
        handle.flush();
        const back = new Uint8Array(4);
        handle.read(back, { at: 0 });
        handle.close();
        out.sync_write = wrote === 4 && back.join() === '1,2,3,4';
    }
    await root.removeEntry('gate-probe.bin');
    return out;
}

onmessage = async ({ data }) => {
    try {
        let result;
        if (data.op === 'boot') result = await boot(data.variant);
        else if (data.op === 'scenario') result = await scenario();
        else if (data.op === 'list') result = store.list(data.name, data.limit);
        else if (data.op === 'probe') result = await probe();
        else if (data.op === 'info') result = JSON.parse(store.info());
        else if (data.op === 'count') result = JSON.parse(store.list(data.name, 100_000)).length;
        postMessage({ id: data.id, result });
    } catch (e) {
        postMessage({ id: data.id, error: String(e?.message ?? e) });
    }
};
