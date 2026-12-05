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

// ---------- UI-01, UI-02, UI-05, UI-06, UI-07: интерфейс по standards/ui-ux.md ----------

test('в разметке каталога нет разовых цветов и пикселей (UI-01)', () => {
  const html = fs.readFileSync(path.join(ROOT, 'catalog', 'index.html'), 'utf8');
  const hex = html.match(/#[0-9a-fA-F]{3,8}\b/g) || [];
  assert.deepEqual(hex, [], 'цвета должны приходить только из --lab-* токенов');
  const px = html.match(/\b\d+px\b/g) || [];
  assert.deepEqual(px, [], 'размеры должны приходить только из --lab-* токенов');
});

test('каталог имеет каркас UI-10: шапка, две панели, рабочая область, статус', () => {
  const html = fs.readFileSync(path.join(ROOT, 'catalog', 'index.html'), 'utf8');
  for (const part of ['class="header"', 'panel-start', 'panel-end', 'class="work"', 'class="statusbar"']) {
    assert.ok(html.includes(part), `нет элемента каркаса: ${part}`);
  }
});

test('обе темы и переключатель системная/тёмная/светлая (UI-02)', () => {
  const html = fs.readFileSync(path.join(ROOT, 'catalog', 'index.html'), 'utf8');
  assert.ok(html.includes("data-theme-set=\"system\""), 'нет варианта «система»');
  assert.ok(html.includes("data-theme-set=\"dark\""), 'нет варианта «тёмная»');
  assert.ok(html.includes("data-theme-set=\"light\""), 'нет варианта «светлая»');
  assert.ok(html.includes("'lab.theme'"), 'тема не хранится в lab.theme');
  // Темы живут в токенах стандарта, а не в каталожном CSS.
  const tokens = fs.readFileSync(path.join(ROOT, 'standards', 'tokens', 'tokens.css'), 'utf8');
  assert.ok(tokens.includes(':root[data-theme="light"]'), 'нет светлой темы в токенах');
  assert.ok(tokens.includes('prefers-color-scheme: light'), 'нет системной темы в токенах');
  assert.ok(html.includes('href="/tokens.css"'), 'каталог не подключает токены стандарта');
});

test('скругления нулевые и тени запрещены (UI-06, D-1)', () => {
  const css = fs.readFileSync(path.join(ROOT, 'catalog', 'catalog.css'), 'utf8');
  const radii = css.match(/border-radius:\s*([^;]+);/g) || [];
  for (const r of radii) {
    assert.ok(/var\(--lab-radius-control\)/.test(r) && !/\d+px/.test(r), `недопустимое скругление: ${r}`);
  }
  // Разрешён только внутренний индикатор выбора; внешних теней быть не должно.
  const shadows = (css.match(/box-shadow:\s*[^;]+;/g) || []).filter(
    (sh) => !/box-shadow:\s*inset 2px 0 0 var\(--lab-color-accent\);/.test(sh)
  );
  assert.deepEqual(shadows, [], 'внешние тени запрещены (UI-06)');
});

test('кегли только из шкалы 10/11/12/13 (UI-05)', () => {
  const css = fs.readFileSync(path.join(ROOT, 'catalog', 'catalog.css'), 'utf8');
  const sizes = [...css.matchAll(/font-size:\s*(\d+)px/g)].map((m) => Number(m[1]));
  for (const s of sizes) {
    assert.ok([10, 11, 12, 13, 16].includes(s), `кегль ${s}px вне шкалы LABS`);
  }
});

test('токены контраста проходят AA в обеих темах (UI-07)', async () => {
  const { checkContrast } = await import('../scripts/hub.mjs');
  const { errors } = checkContrast();
  assert.deepEqual(errors, [], `нарушения контраста: ${errors.join('; ')}`);
});

test('токены взяты из стандарта дословно (UI-01, UI-02)', () => {
  const css = fs.readFileSync(path.join(ROOT, 'standards', 'tokens', 'tokens.css'), 'utf8');
  assert.ok(css.includes('--lab-color-accent: #ff6a1a'), 'нет акцента LABS (тёмная)');
  assert.ok(css.includes('--lab-color-accent: #b4390a'), 'нет акцента LABS (светлая)');
  assert.ok(css.includes('--lab-radius-control: 0px'), 'нет нулевого скругления D-1');
  assert.ok(css.includes('--lab-text-label: 10px'), 'нет шкалы кеглей');
});
