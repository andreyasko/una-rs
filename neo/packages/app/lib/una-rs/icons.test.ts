import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { UNA_ICONS, lucide } from './icons.ts';
import { currentLucideName } from '../util/lucide-renames.ts';

const nodes: Record<string, unknown> = createRequire(import.meta.url)('lucide-static/icon-nodes.json');
const kebab = (pascal: string) => pascal.replace(/([a-z0-9])([A-Z])/g, '$1-$2').replace(/([A-Za-z])(\d)/g, '$1-$2').toLowerCase();

test('Lucide names keep their icon', () => {
    assert.equal(lucide('house'), 'House');
    assert.equal(lucide('messages-square'), 'MessagesSquare');
    assert.equal(lucide('grid-2x2'), 'Grid2x2');
    assert.equal(lucide('film'), 'Film');
});

test("UNA's names draw what UNA draws for them", () => {
    assert.equal(lucide('user'), 'UserRound');
    assert.equal(lucide('users'), 'UsersRound');
    assert.equal(lucide('user-plus'), 'UserRoundPlus');
    assert.equal(lucide('file-alt'), 'FileText');
    assert.equal(lucide('camera-retro'), 'Camera');
    assert.equal(lucide('sign-out-alt'), 'LogOut');
    assert.equal(lucide('cog'), 'Settings');
});

test('no name is a circle, and an object key is only a name', () => {
    assert.equal(lucide(null), 'Circle');
    assert.equal(lucide(''), 'Circle');
    assert.equal(lucide('constructor'), 'Constructor');
});

test('every mapped name is an icon of the installed Lucide', () => {
    for (const [name, target] of Object.entries(UNA_ICONS)) {
        const current = currentLucideName(lucide(name)) ?? '';
        assert.ok(nodes[target] || nodes[kebab(current)], `${name} → ${target}`);
    }
});
