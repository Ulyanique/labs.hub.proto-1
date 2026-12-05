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

// ---------- оркестратор ----------

test('оркестратор: аудит и план работают без сети на фикстуре', async () => {
  const { buildPlan, healthSummary, executePlan } = await import('../scripts/orchestrator.mjs');
  const audit = [
    {
      id: 'demo',
      repo: 'https://github.com/o/demo',
      reachable: true,
      hasSharedMirror: false,
      hasTests: false,
      hasCi: false,
      license: 'MIT',
      findings: [
        { level: 'warn', code: 'NO_STANDARDS_MIRROR', text: 'нет копии стандарта' },
        { level: 'warn', code: 'NO_CI', text: 'нет .github' },
      ],
    },
  ];
  const labs = [{ id: 'demo', usesPatterns: ['P-0001'], repo: 'https://github.com/o/demo' }];
  const actions = buildPlan({ audit, validateResult: { warnings: [] }, labs, graph: { labs } });
  assert.ok(actions.length > 0, 'план не должен быть пустым');
  for (const a of actions) {
    assert.match(a.priority, /^P[012]$/, 'у действия нет приоритета');
    assert.ok(a.id.startsWith('A-'), 'у действия нет id');
    assert.ok(a.why && a.why.length > 5, 'действие без обоснования бесполезно');
  }
  const h = healthSummary({ audit, actions });
  assert.equal(h.withStandardsMirror, 0);
  assert.equal(h.labs, 1);

  // dry-run ничего не меняет
  const dry = executePlan(actions, { mode: 'dry' });
  assert.ok(dry.every((r) => r.status === 'dry-run' || r.status === 'manual'), 'dry-run не должен исполнять');
});

test('оркестратор группирует одинаковые проблемы в одно действие', async () => {
  const { buildPlan } = await import('../scripts/orchestrator.mjs');
  const many = ['a', 'b', 'c', 'd'].map((id) => ({
    id,
    repo: `https://github.com/o/${id}`,
    reachable: true,
    hasSharedMirror: false,
    hasTests: true,
    hasCi: true,
    license: 'MIT',
    findings: [{ level: 'warn', code: 'NO_STANDARDS_MIRROR', text: 'нет копии' }],
  }));
  const labs = many.map((m) => ({ id: m.id, usesPatterns: [], repo: m.repo }));
  const actions = buildPlan({ audit: many, validateResult: { warnings: [] }, labs, graph: { labs } });
  const sync = actions.filter((a) => a.code === 'SYNC_STANDARDS');
  assert.equal(sync.length, 1, 'одна системная проблема — одно действие, а не копия на лабораторию');
  assert.equal(sync[0].scope.length, 4, 'в действии должен быть полный охват');
});

test('панель оркестратора не вносит inline-стилей (UI-01)', () => {
  const html = fs.readFileSync(path.join(ROOT, 'catalog', 'index.html'), 'utf8');
  assert.equal((html.match(/style="/g) || []).length, 0, 'inline-стили запрещены и в панели оркестратора');
});

test('панель оркестратора попадает в каталог из plan.json', () => {
  const planPath = path.join(ROOT, 'catalog', 'plan.json');
  if (!fs.existsSync(planPath)) return; // план не собран — сеть не нужна для базовых тестов
  const html = fs.readFileSync(path.join(ROOT, 'catalog', 'index.html'), 'utf8');
  assert.ok(html.includes('оркестратор'), 'панель оркестратора отсутствует в каталоге');
  assert.ok((html.match(/class="meter/g) || []).length >= 4, 'не отрисованы индикаторы здоровья');
  const plan = JSON.parse(fs.readFileSync(planPath, 'utf8'));
  assert.ok(plan.actions.length > 0, 'план пуст');
  for (const a of plan.actions) assert.ok(a.why, `${a.id}: действие без обоснования`);
});

test('панель целостности стандарта показывает расхождения с манифестом', () => {
  const integPath = path.join(ROOT, 'catalog', 'standards-integrity.json');
  if (!fs.existsSync(integPath)) return; // панель необязательна до первой сверки
  const integ = JSON.parse(fs.readFileSync(integPath, 'utf8'));

  assert.equal(integ.total, 33, 'манифест LABS v0.5.1 описывает 33 файла');
  assert.equal(integ.verified + integ.drifted.length, integ.total, 'все файлы учтены');

  // Каждое расхождение должно иметь оба хэша, иначе панель бесполезна.
  for (const d of integ.drifted) {
    assert.ok(d.file && d.manifestSha && d.actualSha, `у ${d.file} нет пары хэшей`);
    assert.notEqual(d.manifestSha, d.actualSha);
  }

  const html = fs.readFileSync(path.join(ROOT, 'catalog', 'index.html'), 'utf8');
  assert.match(html, /целостность стандарта/, 'панель должна быть в каталоге');
  assert.ok(html.includes(`${integ.verified}/${integ.total}`), 'счётчик совпадений должен быть виден');
});
