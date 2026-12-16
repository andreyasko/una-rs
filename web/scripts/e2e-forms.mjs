// The member pages that hold a form una-rs describes (`layout.form`: /posts/new, /events/new, /discussions/new…),
// drawn by web/src/forms/form.tsx; run by scripts/e2e.mjs with its tools (`t`), and alone with `E2E_ONLY=forms`.
// A guest is refused the page and the write; a member starts a discussion from its section header's action, is
// shown what an empty form lacks, writes a post at 1280 px and creates an event at 375 px from theirs, each opening
// the item made.
//
// No accounts of its own: the run's writer (Wanda) signs in once, and the session the scenario found is put back
// at the end.

export async function formChecks(t) {
    const { API, api, go, js, until, typeText, clickOn, check, ui, send, signInAs, clearSession, viewport, sent, tag, writer } = t;
    const s = 'forms';
    const q = (selector) => `document.querySelector(${JSON.stringify(selector)})`;
    const ready = (name) => q(`[data-ui="layout-form"][data-form="${name}"] [data-ui="form-submit"]`);
    const typeInto = async (selector, text) => {
        await js(`${q(selector)}.focus()`);
        await typeText(text);
    };
    /** A field the browser draws its own picker for (a date and time): set as the picker would. */
    const setValue = (selector, value) => js(`(() => { const e = ${q(selector)}; e.value = ${JSON.stringify(value)}; e.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    const madeAt = async (base) => {
        const ok = await until(`/^\\/${base}\\/\\d+$/.test(location.pathname) && !${ui('layout-form')}`, 10000);
        return ok ? (await js('location.pathname')).split('/').pop() : null;
    };
    const posted = (path, from) => sent.slice(from).filter((r) => r.method === 'POST' && new URL(r.url).pathname === `/api/v1${path}`);
    const cookies = async () =>
        (await send('Network.getAllCookies')).result.cookies.map((c) => ({ name: c.name, value: c.value, domain: c.domain, path: c.path, secure: c.secure, httpOnly: c.httpOnly, ...(c.sameSite ? { sameSite: c.sameSite } : {}), ...(c.session ? {} : { expires: c.expires }) }));
    const found = await cookies();

    // ---------- A guest ----------
    await clearSession();
    await viewport(1280, 800);
    await go('/posts/new');
    await until(ui('not-found'), 8000);
    check(s, 'a guest at /posts/new is shown no form: the page is for members', (await js(`!!${ui('not-found')}`)) && !(await js(`!!${ui('layout-form')}`)), await js(`document.querySelector('h1')?.textContent`));
    const refused = await fetch(`${API}/posts`, { method: 'POST', headers: { 'content-type': 'application/json', accept: 'application/json' }, body: JSON.stringify({ title: `A guest's post ${tag}`, body_html: '<p>Hello</p>' }) });
    check(s, "and una-rs refuses a guest's post", refused.status === 401, refused.status);

    // ---------- The section header's action ----------
    await signInAs(writer);
    await go('/discussions');
    const action = '[data-ui="page-header-action"][href="/discussions/new"]';
    await until(q(action), 8000);
    await clickOn(action);
    const opened = await until(`location.pathname === '/discussions/new' && ${ready('discussions.new')}`, 10000);
    const heading = await js(`document.querySelector('[data-ui="layout-form"] h1')?.textContent.trim() ?? null`);
    check(s, "the Discussions header's action opens /discussions/new, its form under one heading", opened && !!heading && (await js(`document.querySelectorAll('main h1').length`)) === 1, heading);

    // What an empty form lacks, said where it is, and the first of it focused.
    let mark = sent.length;
    await clickOn('[data-ui="form-submit"]');
    const titleWrong = `${q('[data-ui="layout-form"] input[name="title"]')}?.getAttribute('aria-invalid') === 'true'`;
    const shown = await until(`${titleWrong} && ${q('[data-ui="field-error"][data-field="body_html"]')}`, 8000);
    const focus = await js(`document.activeElement?.getAttribute('name')`);
    check(s, 'an empty form is answered field by field (422), and the title takes focus', shown && focus === 'title' && posted('/discussions', mark).length === 1 && (await js('location.pathname')) === '/discussions/new', { focus, sent: posted('/discussions', mark).length });

    const topic = `Where do we meet ${tag}`;
    await typeInto('[data-ui="layout-form"] input[name="title"]', topic);
    const cleared = await until(`!(${titleWrong})`, 3000);
    await typeInto('[data-ui="layout-form"] [data-ui="editor-text"]', 'Friday or Saturday?');
    await clickOn('[data-ui="form-submit"]');
    const discussion = await madeAt('discussions');
    const made = discussion ? await api('GET', `/discussions/${discussion}`, undefined, writer.token) : null;
    check(s, "its error goes as the title is written; the discussion is made and opened", cleared && made?.title === topic && /Friday or Saturday\?/.test(made?.body_html ?? ''), { discussion, title: made?.title });

    // ---------- A post, from the Posts header's action ----------
    await go('/posts');
    const postAction = '[data-ui="page-header-action"][href="/posts/new"]';
    await until(q(postAction), 8000);
    await clickOn(postAction);
    const write = await until(`location.pathname === '/posts/new' && ${ready('posts.new')}`, 10000);
    check(s, "the Posts header's action opens /posts/new with the post's form", write, await js('location.pathname'));
    const title = `Notes from the meeting ${tag}`;
    await typeInto('[data-ui="layout-form"] input[name="title"]', title);
    await typeInto('[data-ui="layout-form"] textarea[name="summary"]', 'What we agreed.');
    await typeInto('[data-ui="layout-form"] [data-ui="editor-text"]', 'We meet on Fridays.');
    mark = sent.length;
    await clickOn('[data-ui="form-submit"]');
    const post = await madeAt('posts');
    const p = post ? await api('GET', `/posts/${post}`, undefined, writer.token) : null;
    check(s, 'the post is published once and opened, with its title, summary and text', p?.title === title && p?.summary === 'What we agreed.' && /We meet on Fridays\./.test(p?.body_html ?? '') && posted('/posts', mark).length === 1, { post, title: p?.title, sent: posted('/posts', mark).length });

    // ---------- An event, on a phone ----------
    await viewport(375, 812);
    await go('/events');
    const eventAction = '[data-ui="page-header-action"][href="/events/new"]';
    await until(q(eventAction), 8000);
    await clickOn(eventAction);
    await until(`location.pathname === '/events/new' && ${ready('events.new')}`, 10000);
    const wide = await js(`document.documentElement.scrollWidth > innerWidth`);
    const zone = await js('Intl.DateTimeFormat().resolvedOptions().timeZone');
    const startZone = await js(`${q('[data-ui="layout-form"] input[name="timezone"]')}?.value ?? null`);
    check(s, "at 375 px the Events header's action opens /events/new, which fits the screen, its time zone the browser's", !wide && startZone === zone, { wide, startZone, zone });
    const name = `Friday meeting ${tag}`;
    await typeInto('[data-ui="layout-form"] input[name="title"]', name);
    await setValue('[data-ui="layout-form"] input[name="starts_at"]', '2027-03-05T18:30');
    await typeInto('[data-ui="layout-form"] input[name="location"]', 'The library');
    mark = sent.length;
    await clickOn('[data-ui="form-submit"]');
    const event = await madeAt('events');
    const e = event ? await api('GET', `/events/${event}`, undefined, writer.token) : null;
    const expected = await js(`new Date('2027-03-05T18:30').toISOString()`);
    check(s, 'the event is made at the time written, in that zone, and opened', e?.title === name && Date.parse(e?.starts_at) === Date.parse(expected) && e?.timezone === zone && e?.location === 'The library' && posted('/events', mark).length === 1, { event, starts_at: e?.starts_at, expected, timezone: e?.timezone });

    // ---------- Back to the session the scenario found ----------
    await viewport(1280, 800);
    await send('Network.clearBrowserCookies');
    if (found.length) await send('Network.setCookies', { cookies: found });
}
