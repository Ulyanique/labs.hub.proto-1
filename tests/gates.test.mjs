import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { validate, splitFrontMatter, loadLabs, loadPatterns } from '../scripts/hub.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

test('реестр проходит строгую проверку без ошибок', () => {
  const { errors } = validate();
  assert.deepEqual(errors, [], `ошибки валидации: ${errors.join('; ')}`);
});

test('у каждой лаборатории есть владелец и срок ревью', () => {
  for (const { rel, doc } of loadLabs()) {
    assert.ok(doc.metadata.owners?.length, `${rel}: нет владельца`);
    assert.match(doc.metadata.review_by, /^\d{4}-\d{2}-\d{2}$/, `${rel}: плохая дата ревью`);
  }
});

test('ни один adopted-паттерн не остаётся без adopter-а', () => {
  const { patterns } = validate();
  const { graph } = validate();
  for (const p of graph.patterns) {
    if (p.status === 'adopted') {
      assert.ok(p.adopters.length > 0, `${p.id} принят, но его никто не использует`);
    }
  }
});

test('паттерн не может быть adopted и experiment одновременно', () => {
  const { warnings } = validate();
  const bad = warnings.filter((w) => w.includes('adopted, но maturity=experiment'));
  assert.deepEqual(bad, [], 'противоречивые статусы паттернов');
});

test('front matter разбирается, тело сохраняется', () => {
  const { data, body } = splitFrontMatter('---\nid: P-0001\ntitle: Тест\n---\n\nТекст');
  assert.equal(data.id, 'P-0001');
  assert.match(body, /Текст/);
});

test('паттерны имеют раздел «Проблема» и «Как принять»', () => {
  for (const { rel, body } of loadPatterns()) {
    assert.match(body, /## Проблема/, `${rel}: нет раздела «Проблема»`);
    assert.match(body, /## Как принять/, `${rel}: нет раздела «Как принять»`);
  }
});

test('все события, на которые подписаны, кем-то публикуются', () => {
  const { warnings } = validate();
  const orphan = warnings.filter((w) => w.includes('но никто его не публикует'));
  assert.deepEqual(orphan, [], 'есть подписки без издателя');
});

test('каталог закоммичен и соответствует реестру', () => {
  const catalogPath = path.join(ROOT, 'catalog', 'labs.json');
  assert.ok(fs.existsSync(catalogPath), 'catalog/labs.json отсутствует — запусти npm run build');
  const catalog = JSON.parse(fs.readFileSync(catalogPath, 'utf8'));
  const { graph } = validate();
  assert.equal(catalog.labs.length, graph.labs.length, 'каталог устарел по числу лабораторий');
});

test('каждый контракт — валидная JSON Schema', () => {
  const dir = path.join(ROOT, 'contracts');
  const files = fs.readdirSync(dir).filter((f) => f.endsWith('.schema.json'));
  assert.ok(files.length > 0, 'нет ни одного контракта');
  for (const f of files) {
    const schema = JSON.parse(fs.readFileSync(path.join(dir, f), 'utf8'));
    assert.equal(schema.$schema, 'https://json-schema.org/draft/2020-12/schema', `${f}: неверный диалект`);
    assert.ok(schema.$id, `${f}: нет $id`);
  }
});
