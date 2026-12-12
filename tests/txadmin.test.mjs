import { test } from 'node:test';
import assert from 'node:assert/strict';
import { health, selectModule } from '../tools/txadmin.mjs';

test('health accepts an optional limit and coerces a numeric string', () => {
    assert.deepEqual(health(200, '{"clients":0}'), { clients: 0 });
    assert.deepEqual(health(200, '{"clients":3,"sv_maxclients":"32","other":1}'),
        { clients: 3, sv_maxclients: 32 });
});

test('health rejects HTTP errors, HTML and invalid JSON', () => {
    assert.throws(() => health(503, '{"clients":0}'));
    for (const body of ['', 'bad', '{"clients":0,"page":"<HTML>"}']) {
        assert.throws(() => health(200, body));
    }
});

test('health checks integer ranges without coercing clients', () => {
    for (const clients of [undefined, null, false, '1', -1, 0.1]) {
        assert.throws(() => health(200, JSON.stringify({ clients })));
    }
    for (const sv_maxclients of [0, -1, '1.1', 'invalid', true, [12]]) {
        assert.throws(() => health(200, JSON.stringify({ clients: 0, sv_maxclients })));
    }
});

test('module selection records requests without loading a module', () => {
    const source = "if (IsDuplicityVersion()) require(GetConvar('mode', 'fallback'))";
    assert.deepEqual(selectModule(source, {}), ['fallback']);
    assert.deepEqual(selectModule(source, { mode: 'child' }), ['child']);
});
