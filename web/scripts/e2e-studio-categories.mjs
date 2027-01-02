// The browser checks of Studio > Categories, run by scripts/e2e.mjs with its tools (`t`):
//
// - the content editor (studio.content alone) adds discussion categories, one inside another and limited to a role they
//   don't have themselves, which stays in their list though the members' list leaves it out for them; edits, moves one
//   with the keyboard and one by dragging, and deletes: refused while it holds others, and with somewhere for its
//   discussions to go;
// - what a form gets wrong is said at its field;
// - someone whose member role holds posts.manage_categories, and no Studio role, finds Categories from the Launcher
//   with the posts' tab alone, and una-rs answers them the same;
// - a member with neither gets no Studio, no code of it and `403`, and a guest `401`.

export async function categoryChecks(t) {
    const { api, API, js, until, clickOn, typeText, key, pick, go, check, ui, viewport, media, shot, words, loadedChunks, chunkOf, STUDIO_CHUNK, clearSession, signInAs, verifyEmail, twoFactor, confirmed, nextCode, password, tag, errors, admin, editor, member } = t;
    const s = 'studio-categories';
    const word = (k, args = {}) => Object.entries(args).reduce((text, [name, value]) => text.replaceAll(`{${name}}`, value), words[`web.studio.content_categories.${k}`]);
    const errorsBefore = errors.length;
    const row = (slug) => `[data-ui="category-row"][data-slug="${slug}"]`;
    const closed = `!document.querySelector('[data-ui="prompt"], .ui-backdrop')`;
    // The seed's site has categories of its own, General and Help: these checks are about the ones they make, by the run's tag.
    const ours = `[...document.querySelectorAll('[data-ui="category-row"]')].filter((r) => r.dataset.slug.endsWith('-${tag}'))`;
    /** Each row as drawn: how deep, its short name, and who sees it. */
    const drawn = () => js(`${ours}.map((r) => r.dataset.depth + r.dataset.slug + (r.querySelector('.u-pill') ? ':' + [...r.querySelectorAll('.u-pill')].map((p) => p.textContent).join('+') : ''))`);
    const order = async (want, ms = 8000) => (await until(`${ours}.map((r) => r.dataset.slug).join() === ${JSON.stringify(want)} && !document.querySelector('[data-ui="categories-table"][aria-busy]')`, ms), (await js(`${ours}.map((r) => r.dataset.slug).join()`)) === want);
    const fill = async (name, text) => {
        await js(`(() => { const i = document.querySelector('[data-ui="category-form"] [name="${name}"]'); i.focus(); i.select(); })()`);
        await typeText(text);
    };
    /** What a request answers to this token: the status, and the problem's code. */
    const answer = async (path, token) => {
        const res = await fetch(API + path, { headers: { accept: 'application/json', ...(token ? { authorization: `Bearer ${token}` } : {}) } });
        const body = await res.json().catch(() => null);
        return `${res.status} ${body?.code ?? ''}`.trim();
    };
    /** The confirm dialog, the first time a change asks for it. */
    const confirm = async (account) => {
        if (!(await until(`${ui('confirm-form')} && document.activeElement?.getAttribute('name') === 'password'`, 6000))) return false;
        await typeText(account.password);
        await js(`document.querySelector('[data-ui="confirm-form"] input[name=code]').focus()`);
        await typeText(await nextCode(account));
        await key('Enter');
        return true;
    };
    const slug = (name) => `${name}-${tag}`;
    /** The discussions' as una-rs lists them to `account`, ours alone. */
    const stored = async (account = editor) => (await api('GET', '/admin/discussions/categories', undefined, account.token)).filter((c) => c.slug.endsWith(`-${tag}`));
    const seeded = await api('GET', '/admin/discussions/categories', undefined, admin.token);
    const last = Math.max(0, ...seeded.map((c) => c.position)) + 1;

    await clearSession();
    await signInAs(editor, { code: true });
    await go('/studio/categories');
    const here = await until(ui('categories'), 8000);
    const tabs = await js(`[...document.querySelectorAll('[data-ui="studio-categories"] [data-ui="tab"]')].map((x) => x.dataset.value).join()`);
    check(s, 'a content editor has a tab for discussions and one for posts, with every category the site has', here && tabs === 'discussions,posts' && (await js(`document.querySelectorAll('[data-ui="category-row"]').length`)) === seeded.length, { tabs, seeded: seeded.map((c) => c.slug) });

    // ---------- Adding ----------
    await clickOn('[data-ui="category-new"]');
    await until(ui('category-form'), 5000);
    await fill('name', 'Новости');
    await clickOn('[data-ui="category-form-submit"]');
    const needsSlug = await until(`document.querySelector('[data-ui="category-form"] [data-field="slug"] [data-ui="field-error"]')?.textContent === ${JSON.stringify(word('slug_needed'))} && document.activeElement?.name === 'slug'`, 4000);
    check(s, "a name with no Latin letters asks for a short name, at its field, with the focus on it", needsSlug, await js(`document.querySelector('[data-ui="category-form"] [data-ui="field-error"]')?.textContent ?? null`));
    await fill('name', `News ${tag}`);
    await clickOn('[data-ui="category-icon-option"][data-value="megaphone"]');
    await clickOn('[data-ui="category-form-submit"]');
    const asked = await confirm(editor);
    const added = await until(`${closed} && document.querySelector('${row(slug('news'))}')`, 8000);
    const made = (await stored())[0];
    check(s, 'New category asks to confirm it is them, then adds it last, with its icon and a short name made from its name', asked && added && made?.icon === 'megaphone' && made?.slug === slug('news') && made?.visible_to === null && made?.position === last, { asked, made });

    await confirmed(editor);
    // The rest of the tree by the API, as another editor would: a second and a third at the top, all at one position.
    const talk = await api('POST', '/admin/discussions/categories', { slug: slug('talk'), name: `Talk ${tag}`, position: last }, editor.token);
    const help = await api('POST', '/admin/discussions/categories', { slug: slug('help'), name: `Help ${tag}`, position: last }, editor.token);
    await go('/studio/categories');
    await order([slug('help'), slug('news'), slug('talk')].join());

    // One inside another, for a role the editor doesn't hold.
    await clickOn('[data-ui="category-new"]');
    await until(ui('category-form'), 5000);
    await fill('name', `Staff ${tag}`);
    await fill('description', 'For moderators');
    await pick('[data-ui="category-parent"]', talk.id);
    await clickOn('[data-ui="category-limited"]');
    await until(`document.querySelector('[data-ui="category-roles"] [data-role="moderator"]')`, 5000);
    await clickOn('[data-ui="category-form-submit"]');
    const needsRole = await until(`document.querySelector('[data-ui="category-roles"] [data-ui="field-error"]')?.textContent === ${JSON.stringify(word('roles_required'))}`, 4000);
    check(s, 'limiting it with no role ticked is refused at the field, not sent as a category nobody sees', needsRole && (await stored()).length === 3, (await stored()).length);
    await clickOn('[data-ui="category-roles"] [data-role="moderator"]');
    await clickOn('[data-ui="category-form-submit"]');
    await until(`${closed} && document.querySelector('${row(slug('staff'))}')`, 8000);
    const tree = await drawn();
    const listed = (await api('GET', '/discussions/categories', undefined, editor.token)).map((c) => c.slug).filter((x) => x.endsWith(`-${tag}`));
    check(s, "a category limited to a role the editor doesn't have is in their list, inside its parent and saying who sees it, though not in the members' list for them", tree.join() === [`0${slug('help')}`, `0${slug('news')}`, `0${slug('talk')}`, `1${slug('staff')}:Moderator`].join() && !listed.includes(slug('staff')) && listed.length === 3, { tree, listed });
    if (await js(`!!document.querySelector('${row(slug('staff'))}')`)) await shot('studio-categories-1280-light');

    // ---------- Editing ----------
    await clickOn(`${row(slug('staff'))} [data-ui="category-edit"]`);
    await until(ui('category-form'), 5000);
    const form = await js(`(() => { const f = document.querySelector('[data-ui="category-form"]'); return { name: f.elements.name.value, slug: f.elements.slug.value, description: f.elements.description.value, limited: f.querySelector('[data-ui="category-limited"]').checked, roles: [...f.querySelectorAll('[name="visible_to"]:checked')].map((i) => i.value).join(), parent: f.querySelector('[data-ui="category-parent"] .ui-select-value')?.textContent.trim() }; })()`);
    check(s, 'Edit opens with what the category has', form.name === `Staff ${tag}` && form.slug === slug('staff') && form.description === 'For moderators' && form.limited && form.roles === 'moderator' && form.parent === `Talk ${tag}`, form);
    await fill('slug', slug('news'));
    await clickOn('[data-ui="category-form-submit"]');
    const taken = await until(`document.querySelector('[data-ui="category-form"] [data-field="slug"] [data-ui="field-error"]')?.textContent === ${JSON.stringify(words['problem.slug_taken'])}`, 6000);
    check(s, "another category's short name is refused at its field", taken, await js(`document.querySelector('[data-ui="category-form"]')?.textContent.slice(0, 200) ?? null`));
    await fill('slug', slug('staff'));
    await fill('name', `Team ${tag}`);
    await clickOn('[data-ui="category-form-submit"]');
    const renamed = await until(`${closed} && document.querySelector('${row(slug('staff'))} [data-ui="category-name"]')?.textContent.trim() === ${JSON.stringify(`Team ${tag}`)}`, 8000);
    const team = (await stored()).find((c) => c.slug === slug('staff'));
    check(s, 'an edit saves what changed and keeps the rest: its limit, its description and its parent', renamed && team.visible_to?.join() === 'moderator' && team.description === 'For moderators' && team.parent_id === talk.id, team);

    // ---------- Moving ----------
    await js(`document.querySelector('${row(slug('talk'))} [data-ui="move-handle"]').focus()`);
    await key('Enter');
    await key('ArrowUp');
    const up = await order([slug('help'), slug('talk'), slug('staff'), slug('news')].join());
    const held = await until(`document.activeElement?.closest('${row(slug('talk'))}') && document.activeElement.getAttribute('aria-pressed') === 'true'`, 3000);
    const place = words['web.studio.move.moved'].replace('{position}', seeded.length + 2).replace('{count}', seeded.length + 3).replace('{place}', word('tab.discussions'));
    const said = await until(`document.querySelector('[data-ui="move-status"]')?.textContent === ${JSON.stringify(place)}`, 3000);
    check(s, 'with the keyboard a category moves up past the one above it, with what is inside it, keeps the focus and says where it is', up && held && said, { up, held, said: await js(`document.querySelector('[data-ui="move-status"]')?.textContent ?? null`) });
    await key('Escape');
    // Onto the lower half of the first, as a drag drops it.
    await js(`(() => {
        const from = document.querySelector('${row(slug('news'))} [data-ui="move-handle"]');
        const onto = document.querySelector('${row(slug('help'))}');
        const data = new DataTransfer();
        const r = onto.getBoundingClientRect();
        const fire = (el, type, y = 0) => el.dispatchEvent(new DragEvent(type, { bubbles: true, cancelable: true, dataTransfer: data, clientX: r.x + 10, clientY: y }));
        fire(from, 'dragstart');
        window.__takes = !fire(onto, 'dragover', r.bottom - 4);
        window.__refuses = fire(document.querySelector('${row(slug('staff'))}'), 'dragover');
        fire(onto, 'drop', r.bottom - 4);
        fire(from, 'dragend');
    })()`);
    const dropped = await order([slug('help'), slug('news'), slug('talk'), slug('staff')].join());
    check(s, 'dragged, it lands beside one with the same parent, and not beside one inside another', dropped && (await js('window.__takes && window.__refuses')), await drawn());
    const inOrder = (await stored()).filter((c) => !c.parent_id).map((c) => c.slug);
    check(s, 'una-rs lists them in that order', inOrder.join() === [slug('help'), slug('news'), slug('talk')].join(), inOrder);

    // ---------- Deleting ----------
    await clickOn(`${row(slug('talk'))} [data-ui="category-delete"]`);
    const holds = await until(`${ui('toast')}?.textContent.includes(${JSON.stringify(words['problem.has_subcategories'])})`, 5000);
    check(s, 'one that holds another says to see to that first, and asks nothing', holds && (await js(`!${ui('category-delete-form')}`)), holds);
    const kept = await api('POST', '/discussions', { title: `Kept ${tag}`, body_html: '<p>Its body.</p>', category_id: made.id }, admin.token);
    await clickOn(`${row(slug('news'))} [data-ui="category-delete"]`);
    await until(ui('category-delete-form'), 5000);
    await clickOn('[data-ui="category-delete-form-submit"]');
    const full = await until(`document.querySelector('[data-ui="category-move-to"] [data-ui="field-error"]')?.textContent.trim() === ${JSON.stringify(words['problem.category_not_empty'])}`, 8000);
    check(s, 'one with discussions in it asks where they go', full, await js(`document.querySelector('[data-ui="category-delete-form"]')?.textContent ?? null`));
    await pick('[data-ui="category-move-to"]', help.id);
    await clickOn('[data-ui="category-delete-form-submit"]');
    const gone = await until(`${closed} && !document.querySelector('${row(slug('news'))}')`, 8000);
    const counts = (await api('GET', '/discussions/categories', undefined, admin.token)).find((c) => c.id === help.id);
    check(s, 'and moves them there as it goes', gone && counts?.count === 1, counts);

    // ---------- Posts ----------
    await clickOn('[data-ui="studio-categories"] [data-ui="tab"][data-value="posts"]');
    await until(`document.querySelector('[data-ui="categories"][data-kind="posts"] [data-ui="category-new"]')?.offsetParent`, 5000);
    const newPost = '[data-ui="categories"][data-kind="posts"] [data-ui="category-new"]';
    for (const name of ['Guides', 'Stories']) {
        await clickOn(newPost);
        await until(ui('category-form'), 5000);
        if (name === 'Guides') check(s, "a post's category has a name and a short name, and nothing a discussion's has besides", await js(`document.querySelector('[data-ui="category-form"]').elements.name && !document.querySelector('[data-ui="category-form"] [data-ui="category-parent"], [data-ui="category-form"] [data-ui="category-roles"]')`), null);
        await fill('name', `${name} ${tag}`);
        await clickOn('[data-ui="category-form-submit"]');
        await until(`${closed} && document.querySelector('${row(slug(name.toLowerCase()))}')`, 8000);
    }
    const posts = async () => (await api('GET', '/admin/posts/categories', undefined, editor.token)).filter((c) => c.slug.endsWith(`-${tag}`)).map((c) => `${c.slug}@${c.position}`).join();
    const first = await posts();
    await js(`document.querySelector('${row(slug('stories'))} [data-ui="move-handle"]').focus()`);
    await key(' ');
    await key('ArrowUp');
    await until(`document.querySelector('[data-ui="categories"][data-kind="posts"] [data-ui="category-row"]')?.dataset.slug === ${JSON.stringify(slug('stories'))}`, 8000);
    await key('Escape');
    const second = await posts();
    check(s, "posts' categories go last as they are added, and move", first.startsWith(slug('guides')) && second.startsWith(slug('stories')), { first, second });
    // An edit keeps the place it has, which the list for everyone doesn't give.
    await clickOn(`${row(slug('stories'))} [data-ui="category-edit"]`);
    await until(ui('category-form'), 5000);
    await fill('name', `Tales ${tag}`);
    await clickOn('[data-ui="category-form-submit"]');
    await until(`${closed} && document.querySelector('${row(slug('stories'))} [data-ui="category-name"]')?.textContent.trim() === ${JSON.stringify(`Tales ${tag}`)}`, 8000);
    check(s, "renaming a post's category keeps its place", (await posts()) === second, await posts());
    await clickOn(`${row(slug('stories'))} [data-ui="category-delete"]`);
    await until(ui('category-delete-form'), 5000);
    await clickOn('[data-ui="category-delete-form-submit"]');
    const removed = await until(`${closed} && !document.querySelector('${row(slug('stories'))}')`, 8000);
    check(s, 'and Delete takes it away', removed && !(await posts()).includes(slug('stories')), await posts());

    // ---------- A phone, dark ----------
    await viewport(390, 844);
    await go('/studio/categories');
    await until(`document.querySelector('${row(slug('staff'))}')`, 8000);
    const wide = await js('document.documentElement.scrollWidth');
    await shot('studio-categories-390-light');
    // A category with nothing beside it to move past: its card has no empty line for the order. In the dark.
    const alone = await js(`(() => { const r = document.querySelector('${row(slug('staff'))}'); r.scrollIntoView({ block: 'center' }); return getComputedStyle(r.querySelector('.category-order')).display; })()`);
    await media({ dark: true });
    await shot('studio-categories-390-dark');
    await clickOn(`${row(slug('staff'))} [data-ui="category-edit"]`);
    await until(ui('category-form'), 5000);
    // As laid out: the dialog is still growing into its size when it is measured.
    const dialog = await js(`(() => { const p = document.querySelector('[data-ui="prompt"]'); return { fits: p.scrollWidth <= p.clientWidth + 1, icon: ['blockSize', 'inlineSize'].map((k) => parseFloat(getComputedStyle(document.querySelector('[data-ui="category-icon-option"]'))[k])) }; })()`);
    check(s, 'at 390 px the list and the form fit, and an icon is 44 px to a finger', wide <= 390 && alone === 'none' && dialog.fits && dialog.icon.every((px) => px >= 44), { wide, alone, dialog });
    await shot('studio-category-form-390-dark');
    await media();
    await key('Escape');
    await until(closed, 5000);
    await viewport(1280, 800);

    // ---------- Someone who may manage posts' categories, and nothing else of Studio ----------
    const keeper = { email: `web-e2e-cato-${tag}@example.test`, password: password(), name: 'Cato Keeper' };
    // From an address of their own: the run's accounts are at what una-rs takes from one address in an hour.
    const joined = await fetch(`${API}/auth/register`, { method: 'POST', headers: { 'content-type': 'application/json', 'x-forwarded-for': '10.77.0.9' }, body: JSON.stringify({ email: keeper.email, password: keeper.password, display_name: keeper.name, handle: `cato${tag}`, client: 'native' }) });
    keeper.token = (await joined.json()).session.token;
    verifyEmail(keeper.email);
    const role = `e2e_keeper_${tag}`;
    await confirmed(admin);
    await api('POST', '/admin/roles', { key: role, title: 'Keeper', copy_from: 'member' }, admin.token);
    await api('PUT', `/admin/roles/${role}/permissions/posts.manage_categories`, { allowed: true, quota: null }, admin.token);
    const account = (await api('GET', `/admin/accounts?q=${encodeURIComponent(keeper.email)}`, undefined, admin.token)).items[0];
    await api('PUT', `/admin/accounts/${account.id}/roles/${role}`, {}, admin.token);
    await twoFactor(keeper);
    await clearSession();
    await signInAs(keeper, { code: true });
    const link = await js(`!!${ui('nav-studio')}`);
    await go('/studio');
    await until(ui('studio-app'), 8000);
    const apps = await js(`[...document.querySelectorAll('[data-ui="studio-app"]')].map((a) => a.dataset.area).join()`);
    check(s, 'who holds posts.manage_categories and no Studio role finds Studio, with Categories alone in it', link && apps === 'categories', { link, apps });
    await clickOn('[data-ui="studio-app"][data-area="categories"]');
    await until(`document.querySelector('${row(slug('guides'))}')`, 8000);
    const own = await js(`[...document.querySelectorAll('[data-ui="studio-categories"] [data-ui="tab"]')].map((x) => x.dataset.value).join()`);
    const answers = { posts: await answer('/admin/posts/categories', keeper.token), discussions: await answer('/admin/discussions/categories', keeper.token) };
    check(s, "and the posts' tab alone, as una-rs answers them: 403 for the discussions'", own === 'posts' && answers.posts === '200' && answers.discussions === '403 permission_denied', { own, answers });

    // ---------- Refused ----------
    await clearSession();
    await signInAs(member);
    await go('/studio/categories');
    await until(ui('not-found'), 8000);
    const told = await js(`document.querySelector('h1')?.textContent`);
    const chunks = await loadedChunks();
    const denied = [await answer('/admin/discussions/categories', member.token), await answer('/admin/posts/categories', member.token)];
    const guest = [await answer('/admin/discussions/categories'), await answer('/admin/posts/categories')];
    check(s, 'a member is told Studio is not open to them, loads none of its code, and una-rs refuses them and a guest both lists', told === words['web.studio.denied.title'] && !chunks.includes(STUDIO_CHUNK) && !chunks.includes(chunkOf('src/studio/categories.tsx')) && denied.every((a) => a === '403 permission_denied') && guest.every((a) => a.startsWith('401')), { told, denied, guest });
    check(s, 'and nothing went wrong in the page meanwhile', errors.length === errorsBefore, errors.slice(errorsBefore));

    // The site as it was, for the scenarios after.
    await confirmed(admin);
    await api('DELETE', `/discussions/${kept.id}`, undefined, admin.token);
    for (const c of (await api('GET', '/admin/posts/categories', undefined, admin.token)).filter((x) => x.slug.endsWith(`-${tag}`))) await api('DELETE', `/admin/posts/categories/${c.id}`, undefined, admin.token);
    for (const c of [team, talk]) await api('DELETE', `/admin/discussions/categories/${c.id}`, undefined, admin.token);
    await api('DELETE', `/admin/discussions/categories/${help.id}?move_to=${seeded[0].id}`, undefined, admin.token);
    await api('DELETE', `/admin/accounts/${account.id}/roles/${role}`, undefined, admin.token);
    await api('DELETE', `/admin/roles/${role}`, undefined, admin.token);
    await clearSession();
}
