import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const PROPOSAL = path.join(ROOT, 'docs/proposals/graph-interoperability-fixtures-v0.1');
const manifest = JSON.parse(fs.readFileSync(path.join(PROPOSAL, 'manifest.json'), 'utf8'));

test('graph-interchange fixture inventory stays explicitly non-normative', () => {
  assert.equal(manifest.status, 'draft-only');
  assert.equal(manifest.normative, false);
  assert.equal(manifest.pinnedCandidates.proto1.ref, 'da7cb7eea1de2ef4aff2bea60dbd52f484c26421');
  assert.equal(manifest.pinnedCandidates.proto2.ref, 'a1fd9abc914e6551ac51ec09d94203bda1558ebf');
  assert.ok(manifest.cases.length > 0, 'fixture inventory is empty');
});

test('all fixture references are local, unique by case, and valid JSON', () => {
  const seenCases = new Set();
  let fixtureCount = 0;

  for (const fixtureCase of manifest.cases) {
    assert.ok(fixtureCase.id, 'case without id');
    assert.equal(seenCases.has(fixtureCase.id), false, `duplicate case id: ${fixtureCase.id}`);
    seenCases.add(fixtureCase.id);
    assert.ok(fixtureCase.status, `${fixtureCase.id}: missing status`);
    assert.ok(fixtureCase.fixtures && Object.keys(fixtureCase.fixtures).length > 0, `${fixtureCase.id}: no fixtures`);

    for (const relativePath of Object.values(fixtureCase.fixtures)) {
      assert.equal(typeof relativePath, 'string', `${fixtureCase.id}: non-string fixture path`);
      assert.equal(path.isAbsolute(relativePath), false, `${fixtureCase.id}: absolute fixture path`);
      assert.equal(relativePath.split(/[\\/]/).includes('..'), false, `${fixtureCase.id}: path traversal`);

      const file = path.resolve(PROPOSAL, relativePath);
      assert.ok(file.startsWith(`${PROPOSAL}${path.sep}`), `${fixtureCase.id}: fixture escaped proposal directory`);
      assert.ok(fs.existsSync(file), `${fixtureCase.id}: missing fixture ${relativePath}`);
      const value = JSON.parse(fs.readFileSync(file, 'utf8'));
      assert.ok(value && typeof value === 'object' && !Array.isArray(value), `${fixtureCase.id}: fixture is not a JSON object`);
      fixtureCount++;
    }
  }

  assert.equal(fixtureCount, 14, 'update the expected inventory count when fixtures change');
});
