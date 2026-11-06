// Screenshots the same pages on a stock UNA and on una-rs's NEO, at phone
// and desktop sizes, and writes a side-by-side report to `out/index.html`.
//
//   node compare.mjs                      guests, both sizes
//   node compare.mjs --member             signed in (credentials below)
//   node compare.mjs --only=posts,groups  some pages
//
// Sites: UNA_BASE (default http://localhost:8190), RS_BASE (default
// http://localhost:3010). Signing in reads VISUAL_UNA_LOGIN and
// VISUAL_UNA_PASSWORD, VISUAL_RS_EMAIL and VISUAL_RS_PASSWORD from the
// environment; they're never written anywhere.
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { chromium } from 'playwright';

const here = import.meta.dirname;
const args = new Map(process.argv.slice(2).map((a) => a.replace(/^--/, '').split('=')).map(([k, v]) => [k, v ?? true]));
const member = args.has('member');
const only = typeof args.get('only') === 'string' ? new Set(args.get('only').split(',')) : null;
const sites = {
    una: process.env.UNA_BASE ?? 'http://localhost:8190',
    rs: process.env.RS_BASE ?? 'http://localhost:3010',
};
const sizes = [
    { name: 'phone', width: 390, height: 844, isMobile: true },
    { name: 'desktop', width: 1280, height: 900, isMobile: false },
];
const pages = JSON.parse(readFileSync(join(here, 'pages.json'), 'utf8')).filter(
    (p) => (!only || only.has(p.name)) && !(member ? p.guestOnly : p.memberOnly),
);
const out = join(here, 'out', member ? 'member' : 'guest');
mkdirSync(out, { recursive: true });

/** Signs in on one site in `context`, from the environment. */
async function signIn(context, site) {
    const page = await context.newPage();
    if (site === 'una') {
        const login = process.env.VISUAL_UNA_LOGIN;
        const password = process.env.VISUAL_UNA_PASSWORD;
        if (!login || !password) throw new Error('Set VISUAL_UNA_LOGIN and VISUAL_UNA_PASSWORD.');
        await page.goto(`${sites.una}/login`, { waitUntil: 'networkidle' });
        await page.locator('input[name="ID"]').first().fill(login);
        await page.locator('input[name="Password"]').first().fill(password);
        await page.locator('input[name="Password"]').first().press('Enter');
    } else {
        const email = process.env.VISUAL_RS_EMAIL;
        const password = process.env.VISUAL_RS_PASSWORD;
        if (!email || !password) throw new Error('Set VISUAL_RS_EMAIL and VISUAL_RS_PASSWORD.');
        await page.goto(`${sites.rs}/login`, { waitUntil: 'networkidle' });
        await page.locator('input[type="email"], input[name="email"]').first().fill(email);
        await page.locator('input[type="password"]').first().fill(password);
        await page.locator('input[type="password"]').first().press('Enter');
    }
    await page.waitForLoadState('networkidle').catch(() => {});
    await page.waitForTimeout(1500);
    await page.close();
}

const browser = await chromium.launch();
const rows = [];
try {
    for (const size of sizes) {
        const contexts = {};
        for (const site of ['una', 'rs']) {
            contexts[site] = await browser.newContext({
                viewport: { width: size.width, height: size.height },
                isMobile: size.isMobile,
                hasTouch: size.isMobile,
                deviceScaleFactor: 1,
                colorScheme: 'light',
                reducedMotion: 'reduce',
            });
            if (member) await signIn(contexts[site], site);
        }
        for (const entry of pages) {
            const shots = {};
            for (const site of ['una', 'rs']) {
                const page = await contexts[site].newPage();
                const file = `${entry.name}-${size.name}-${site}.png`;
                let status = 0;
                try {
                    const response = await page.goto(sites[site] + entry[site], { waitUntil: 'networkidle', timeout: 30_000 });
                    status = response?.status() ?? 0;
                    await page.waitForTimeout(1200);
                    // Next.js's dev badge sits over the header in development.
                    if (site === 'rs') await page.addStyleTag({ content: 'nextjs-portal{display:none!important}' });
                    // UNA's first-run tour covers the page.
                    const tour = page.locator('.shepherd-button-secondary');
                    if (await tour.count()) await tour.first().click().catch(() => {});
                    const opener = entry.open?.[site];
                    if (opener) {
                        await page.locator(`${opener} >> visible=true`).first().click({ timeout: 5000 });
                        await page.waitForTimeout(800);
                    }
                    await page.screenshot({ path: join(out, file), fullPage: !opener });
                } catch (error) {
                    shots[site] = { file: null, status, error: String(error.message ?? error).split('\n')[0] };
                    await page.close();
                    continue;
                }
                shots[site] = { file, status };
                await page.close();
            }
            rows.push({ entry, size: size.name, shots });
            console.log(`${entry.name} ${size.name}: una ${shots.una.status || shots.una.error} / rs ${shots.rs.status || shots.rs.error}`);
        }
        for (const context of Object.values(contexts)) await context.close();
    }
} finally {
    await browser.close();
}

const cell = (site, shot, entry) =>
    shot.file
        ? `<figure><figcaption>${site === 'una' ? 'UNA' : 'una-rs'} · <code>${entry[site]}</code> · ${shot.status}</figcaption><img loading="lazy" src="${shot.file}"></figure>`
        : `<figure><figcaption>${site === 'una' ? 'UNA' : 'una-rs'} · <code>${entry[site]}</code></figcaption><p class="err">${shot.error}</p></figure>`;
writeFileSync(
    join(out, 'index.html'),
    `<!doctype html><meta charset="utf-8"><title>Visual parity (${member ? 'member' : 'guest'})</title>
<style>
body{font:14px system-ui;margin:16px;background:#f4f4f5;color:#18181b}
section{margin:24px 0}h2{font-size:16px;margin:0 0 8px}
.pair{display:grid;grid-template-columns:1fr 1fr;gap:12px;align-items:start}
figure{margin:0;background:#fff;border:1px solid #e4e4e7;border-radius:8px;overflow:hidden}
figcaption{padding:6px 10px;border-bottom:1px solid #e4e4e7;font-size:12px}
img{display:block;width:100%}.err{color:#b91c1c;padding:10px}
</style>
<h1>Stock UNA and una-rs, ${member ? 'signed in' : 'as a guest'}</h1>
${rows
    .map(({ entry, size, shots }) => `<section><h2>${entry.name} · ${size}</h2><div class="pair">${cell('una', shots.una, entry)}${cell('rs', shots.rs, entry)}</div></section>`)
    .join('\n')}`,
);
console.log(`Report: ${join(out, 'index.html')}`);
