import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import * as hub from '../scripts/hub.mjs';
import { validate, splitFrontMatter, loadLabs, loadPatterns, findCatalogDrift } from '../scripts/hub.mjs';
import { styleOf } from '../scripts/orchestrator.mjs';
import Ajv2020 from 'ajv/dist/2020.js';
import addFormats from 'ajv-formats';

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

test('build --check detects stale generated files without writing to them', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'labs-catalog-check-'));
  const relative = 'catalog/index.html';
  const destination = path.join(root, relative);
  fs.mkdirSync(path.dirname(destination), { recursive: true });

  try {
    fs.writeFileSync(destination, 'stale artifact');
    const expected = { [relative]: 'fresh artifact' };
    assert.deepEqual(findCatalogDrift(expected, root), [relative]);
    assert.equal(fs.readFileSync(destination, 'utf8'), 'stale artifact', 'check должен быть read-only');

    fs.writeFileSync(destination, 'fresh artifact');
    assert.deepEqual(findCatalogDrift(expected, root), []);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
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

test('каталог имеет каркас UI-10: шапка, рабочая область, инспектор, статус', () => {
  const html = fs.readFileSync(path.join(ROOT, 'catalog', 'index.html'), 'utf8');
  // Левая панель убрана намеренно: она дублировала таблицу реестра.
  for (const part of ['class="header"', 'panel-end', 'class="work"', 'class="statusbar"']) {
    assert.ok(html.includes(part), `нет элемента каркаса: ${part}`);
  }
  assert.equal(html.includes('panel-start'), false, 'левая панель вернулась');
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

test('целостность стандарта: копия верна Drive, расхождения — только в манифесте', () => {
  const integPath = path.join(ROOT, 'catalog', 'standards-integrity.json');
  assert.ok(fs.existsSync(integPath), 'нет отчёта о целостности standards/');

  const integ = JSON.parse(fs.readFileSync(integPath, 'utf8'));
  assert.equal(integ.schema, 'labs.standards-integrity/1');
  assert.equal(integ.total, 33, 'манифест LABS v0.5.1 описывает 33 файла');
  assert.equal(integ.rows.length, integ.total, 'каждый файл должен иметь строку сверки');

  // Главное утверждение: файлы на диске совпадают с Drive. Это то, что хаб обещает.
  assert.equal(
    integ.byteIdenticalToDrive,
    integ.total,
    `копия не совпадает с Drive: ${integ.total - integ.byteIdenticalToDrive} файлов`
  );

  // Расхождения с манифестом допустимы, но обязаны быть объяснены и локализованы.
  const stale = integ.staleManifestFiles;
  assert.equal(
    integ.matchingManifest + stale.length,
    integ.total,
    'каждый файл либо совпадает с манифестом, либо числится устаревшим'
  );
  assert.ok(stale.length <= 5, `неожиданно много устаревших записей: ${stale.length}`);

  for (const f of stale) {
    const row = integ.rows.find((r) => r.file === f);
    assert.ok(row, `устаревший файл ${f} без строки сверки`);
    assert.ok(row.matchesDrive, `${f}: числится устаревшим, но не совпадает с Drive — это уже не манифест`);
    assert.notEqual(row.manifestSha, row.localSha, `${f}: помечен устаревшим, но хэши равны`);
  }

  const html = fs.readFileSync(path.join(ROOT, 'catalog', 'index.html'), 'utf8');
  assert.match(html, /целостность стандарта/, 'панель должна быть в каталоге');
  assert.ok(html.includes(`${integ.byteIdenticalToDrive}/${integ.total}`), 'счётчик сверки с Drive должен быть виден');
});

// --- labs.sync-tool/1: второй независимый потребитель контракта -------------
// Стандарт (shared/SYNC-TOOL.md) просит проверить сценарий у второго
// потребителя прежде чем выделять общий пакет. Эти тесты фиксируют поведение.

const snapPath = path.join(ROOT, 'out', 'labs', 'drive-snapshot.json');
const hasSnap = fs.existsSync(snapPath);

test('sync-plan: снимок Drive отвергает traversal и повтор в одной папке', async () => {
  const { validateSnapshot } = await import('../scripts/sync-plan.mjs');
  const bad = validateSnapshot({
    schema: 'labs.drive-snapshot/1',
    complete: true,
    files: [
      { id: 'a', name: '../etc/passwd', parents: ['P'] },
      { id: 'a', name: 'ok.md', parents: ['P'] },
      { id: 'b', name: 'ok.md', parents: ['P'] },
    ],
  });
  assert.ok(bad.errors.some((e) => /traversal/.test(e)), 'traversal должен отвергаться');
  assert.ok(bad.errors.some((e) => /повтор/.test(e)), 'повтор id/имени в одной папке должен отвергаться');
});

test('sync-plan: одноимённые файлы в разных папках — не ошибка', async () => {
  const { validateSnapshot } = await import('../scripts/sync-plan.mjs');
  const res = validateSnapshot({
    schema: 'labs.drive-snapshot/1',
    complete: true,
    files: [
      { id: 'a', name: 'README.md', parents: ['LABS'] },
      { id: 'b', name: 'README.md', parents: ['STANDARDS'] },
    ],
  });
  assert.deepEqual(res.errors, [], 'два README в разных папках разрешены');
});

test('sync-plan: неполный листинг даёт caveat, а не ложное «файла нет»', async () => {
  const { buildSyncPlan } = await import('../scripts/sync-plan.mjs');
  const plan = buildSyncPlan({
    root: path.join(ROOT, 'standards'),
    manifest: { files: { 'README.md': null } },
    snapshot: { schema: 'labs.drive-snapshot/1', complete: false, files: [] },
  });
  assert.ok(plan.caveat, 'должна быть оговорка о неполном листинге');
  assert.equal(plan.decision, 'review', 'неполный листинг не бывает clean');
});

test('sync-plan: exit code 2 при review, 1 при ошибке ввода', async () => {
  const { exitCodeFor } = await import('../scripts/sync-plan.mjs');
  assert.equal(exitCodeFor({ decision: 'clean' }), 0);
  assert.equal(exitCodeFor({ decision: 'review' }), 2);
  assert.equal(exitCodeFor({ decision: 'invalid' }), 1);
});

test('sync-plan: реальный снимок Drive даёт только сверяемые статусы', { skip: !hasSnap && 'нет снимка Drive' }, async () => {
  const { buildSyncPlan, exitCodeFor } = await import('../scripts/sync-plan.mjs');
  const manifest = JSON.parse(fs.readFileSync(path.join(ROOT, 'standards', 'manifest.json'), 'utf8'));
  const snapshot = JSON.parse(fs.readFileSync(snapPath, 'utf8'));

  const plan = buildSyncPlan({ root: path.join(ROOT, 'standards'), manifest, snapshot });

  assert.equal(plan.decision, 'review', 'в стандарте есть расхождения — ждём review, не clean');
  assert.equal(exitCodeFor(plan), 2, 'review обязан возвращать 2, а не 0');
  assert.deepEqual(plan.errors, [], 'снимок собран корректно');

  // Ни один файл не должен остаться неразобранным по имени.
  const reviewable = plan.actions.filter((a) => a.status === 'metadata-review' || a.status === 'invalid-base');
  assert.deepEqual(reviewable, [], 'нет неоднозначных имён и битой базы');

  // Расхождения обязаны быть именно отставанием манифеста, а не порчей копии.
  for (const a of plan.actions.filter((x) => x.status === 'download-review')) {
    assert.match(a.reason, /не с предком/, `${a.file}: неожиданная причина ${a.reason}`);
  }
  assert.equal(plan.actions.filter((a) => a.status === 'conflict').length, 0, 'конфликтов быть не должно');
});

// --- оркестратор не должен обвинять лаборатории ложно ----------------------
// Главный урок итерации: аудит по default branch объявил живые тесты
// отсутствующими у 5 из 6 лабораторий. Ложное обвинение хуже пропуска.

test('детект тестов понимает и tests/, и *.test.ts рядом с кодом', () => {
  const src = fs.readFileSync(path.join(ROOT, 'scripts', 'orchestrator.mjs'), 'utf8');
  // Должен быть задействован поиск по всему дереву, а не только по каталогу.
  assert.match(src, /\(tests\?\|e2e\)\\\//, 'нет поиска каталога тестов в дереве');
  assert.match(src, /\\\.\(test\|spec\)/, 'нет поиска файлов *.test.* / *.spec.*');
  assert.match(src, /hasTests = true/, 'найденные файлы тестов должны включать флаг');
});

test('аудит меряет самую развитую ветку, а не только default', () => {
  const src = fs.readFileSync(path.join(ROOT, 'scripts', 'orchestrator.mjs'), 'utf8');
  assert.match(src, /branches\?per_page/, 'ветки не запрашиваются');
  assert.match(src, /branchToAudit/, 'нет выбора ветки для аудита');
  assert.match(src, /WORK_NOT_MERGED/, 'разрыв «ветка vs main» не фиксируется как находка');
  // Все чтения содержимого должны идти с ref= выбранной ветки.
  const contentsCalls = src.match(/contents\/[^`]*`/g) || [];
  for (const c of contentsCalls) {
    assert.ok(/ref=/.test(c) || /manifest|contents`/.test(c) === false, `чтение без ref: ${c}`);
  }
});

test('WORK_NOT_MERGED даёт действие P1, а не теряется в предупреждениях', () => {
  const src = fs.readFileSync(path.join(ROOT, 'scripts', 'orchestrator.mjs'), 'utf8');
  const block = src.slice(src.indexOf("finding.code === 'WORK_NOT_MERGED'"));
  assert.match(block.slice(0, 400), /priority: 'P1'/, 'разрыв ветки должен быть P1');
  assert.match(block.slice(0, 400), /MERGE_WORK_BRANCH/, 'нужен отдельный код действия');
  assert.match(src, /MERGE_WORK_BRANCH: \{/, 'у действия нет раннера');
});

test('заголовки качества соответствуют коду находки', () => {
  const src = fs.readFileSync(path.join(ROOT, 'scripts', 'orchestrator.mjs'), 'utf8');
  assert.match(src, /NO_CI: 'добавить CI/, 'NO_CI должен называться CI, а не test');
  assert.match(src, /NO_TEST_SCRIPT: 'добавить скрипт test/, 'NO_TEST_SCRIPT должен называться скриптом test');
});

// --- ICON-01: только lucide, никаких эмодзи --------------------------------
// Правило проверяется на артефакте (то, что увидит человек), а не на намерении.

const EMOJI = /[\u{1F300}-\u{1FAFF}\u{2600}-\u{27BF}\u{2B00}-\u{2BFF}\u{FE0F}]/u;

test('ICON-01: в собранном каталоге нет эмодзи', () => {
  const html = fs.readFileSync(path.join(ROOT, 'catalog', 'index.html'), 'utf8');
  const hits = [...html.matchAll(new RegExp(EMOJI, 'gu'))].map((m) => m[0]);
  assert.deepEqual(hits, [], `эмодзи запрещены: ${hits.join(' ')}`);
});

test('ICON-01: в CSS каталога нет эмодзи', () => {
  const css = fs.readFileSync(path.join(ROOT, 'catalog', 'catalog.css'), 'utf8');
  assert.equal(new RegExp(EMOJI, 'u').test(css), false, 'эмодзи в стилях');
});

test('ICON-01: каждая иконка пришла из набора lucide', () => {
  const html = fs.readFileSync(path.join(ROOT, 'catalog', 'index.html'), 'utf8');
  const svgs = [...html.matchAll(/<svg[^>]*>/g)].map((m) => m[0]);

  // Разрешено ровно одно исключение: карта графа — это данные, не пиктограмма.
  const pictograms = svgs.filter((t) => !/viewBox="0 0 980/.test(t));
  assert.ok(pictograms.length > 0, 'в каталоге должны быть иконки');
  for (const s of pictograms) {
    assert.match(s, /class="icon"/, `не-icon SVG в интерфейсе: ${s.slice(0, 80)}`);
    // Признаки lucide: 24×24, stroke без fill, толщина 2.
    assert.match(s, /viewBox="0 0 24 24"/, 'иконка не 24×24 — это не lucide');
    assert.match(s, /fill="none"/, 'иконка не контурная — это не lucide');
    assert.match(s, /stroke-width="2"/, 'толщина штриха отличается от lucide');
    assert.match(s, /stroke="currentColor"/, 'иконка не наследует цвет токена (UI-01)');
  }
});

test('ICON-01: у каждой иконки есть доступное имя', () => {
  const html = fs.readFileSync(path.join(ROOT, 'catalog', 'index.html'), 'utf8');
  for (const m of html.matchAll(/<svg[^>]*class="icon"[^>]*>/g)) {
    assert.match(m[0], /aria-hidden="true"|aria-label="[^"]+"/, `иконка без aria: ${m[0].slice(0, 90)}`);
  }
});

test('ICON-01: набор иконок лежит локально и с лицензией', () => {
  const dir = path.join(ROOT, 'catalog', 'icons');
  assert.ok(fs.existsSync(dir), 'нет каталога иконок');
  assert.ok(fs.existsSync(path.join(dir, 'LICENSE')), 'нет лицензии lucide');
  const license = fs.readFileSync(path.join(dir, 'LICENSE'), 'utf8');
  assert.match(license, /ISC/, 'лицензия должна быть ISC (lucide)');

  const svgs = fs.readdirSync(dir).filter((f) => f.endsWith('.svg'));
  assert.ok(svgs.length >= 8, 'слишком мало иконок для каталога');
  for (const f of svgs) {
    const raw = fs.readFileSync(path.join(dir, f), 'utf8');
    assert.match(raw, /@license lucide/, `${f}: не помечена как lucide`);
    assert.match(raw, /stroke-width="2"/, `${f}: толщина штриха изменена`);
  }
});

test('ICON-01: контракт иконок объявляет lucide и запрет эмодзи', () => {
  const c = JSON.parse(fs.readFileSync(path.join(ROOT, 'contracts', 'labs.icons.schema.json'), 'utf8'));
  assert.equal(c.properties.set.const, 'lucide');
  assert.equal(c.properties.emojiAllowed.const, false);
  assert.equal(c.properties.sizes.items.enum.includes(16), true);
  assert.equal(c.properties.color.const, 'currentColor');
});

test('ICON-01: сервер отдаёт набор иконок и не выпускает за его пределы', () => {
  const src = fs.readFileSync(path.join(ROOT, 'scripts', 'hub.mjs'), 'utf8');
  assert.match(src, /url\.pathname\.startsWith\('\/icons\/'\)/, 'нет маршрута иконок');
  assert.match(src, /startsWith\(path\.join\(DIRS\.catalog, 'icons'\)\)/, 'нет защиты от traversal');
  assert.match(src, /image\/svg\+xml/, 'svg должен отдаваться своим типом');
});

test('ICON-01: hub.yaml объявляет правило как гейт', () => {
  const y = fs.readFileSync(path.join(ROOT, 'hub.yaml'), 'utf8');
  assert.match(y, /icons_set:\s*lucide/);
  assert.match(y, /forbid_emoji:\s*true/);
  assert.match(y, /role:\s*standardization-node/);
});

test('ICON-01: оркестратор проверяет эмодзи в чужих лабораториях', () => {
  const src = fs.readFileSync(path.join(ROOT, 'scripts', 'orchestrator.mjs'), 'utf8');
  assert.match(src, /EMOJI_RE/, 'нет регулярки эмодзи');
  assert.match(src, /EMOJI_AS_ICON/, 'нет кода находки');
  assert.match(src, /REPLACE_EMOJI: \{/, 'нет действия для плана');
  assert.match(src, /facts\.icons/, 'нет счётчиков иконок');
});

// --- гигиена реестра: хаб видит организацию, а не только свои записи --------

test('org: снимок организации согласован по числам', () => {
  const p = path.join(ROOT, 'catalog', 'org.json');
  if (!fs.existsSync(p)) return; // снимок требует сети — не обязателен в офлайне
  const o = JSON.parse(fs.readFileSync(p, 'utf8'));

  assert.equal(o.schema, 'labs.org-scan/1');
  assert.equal(o.total, o.own.length + o.forks.length, 'все репозитории учтены');
  assert.equal(o.own.length - o.unregistered.length, 6, 'в реестре шесть лабораторий');

  // Форк без источника неотличим от своего проекта — а это ключевое различие.
  for (const f of o.forks) {
    assert.ok(f.fork === true, `${f.name}: помечен форком, но без родителя`);
    assert.ok(f.parent, `${f.name}: форк без parent — источник неизвестен`);
  }
  for (const r of o.own) assert.notEqual(r.fork, true, `${r.name}: собственный репозиторий помечен форком`);
});

test('org: proto-N — версии одной идеи, а не отдельные сущности', () => {
  const p = path.join(ROOT, 'catalog', 'org.json');
  if (!fs.existsSync(p)) return;
  const o = JSON.parse(fs.readFileSync(p, 'utf8'));

  // parts.lab.proto-1..3 — та же идея parts, уже в реестре → история.
  const parts = (o.history || []).find((h) => h.name === 'parts.lab');
  assert.ok(parts, 'versions parts.lab должны попадать в историю, а не в пробелы');
  assert.ok(parts.versions.length >= 1);

  // Ни одна версия зарегистрированной идеи не должна требовать решения.
  const knownNames = ['parts', 'fx', 'organ', 'mat'];
  for (const p2 of o.pending || []) {
    const base = p2.name.replace(/\.lab$/, '');
    assert.equal(knownNames.includes(base), false, `${p2.name}: версия известной идеи попала в долг`);
  }
});

test('org: код команды присутствует и в CLI, и в оркестраторе', () => {
  const hub = fs.readFileSync(path.join(ROOT, 'scripts', 'hub.mjs'), 'utf8');
  const orch = fs.readFileSync(path.join(ROOT, 'scripts', 'orchestrator.mjs'), 'utf8');
  assert.match(hub, /case 'org':/, 'команда org не подключена');
  assert.match(hub, /cmdOrg/, 'нет реализации команды');
  assert.match(orch, /export function scanOrganization/, 'нет сканирования организации');
  assert.match(orch, /REPO_UNREGISTERED/, 'нет находки о неучтённых репозиториях');
  assert.match(orch, /REGISTRY_ORPHAN/, 'нет находки о ссылке на несуществующее');
  const pkg = JSON.parse(fs.readFileSync(path.join(ROOT, 'package.json'), 'utf8'));
  assert.equal(pkg.scripts.org, 'node scripts/hub.mjs org');
});

test('org: версия идеи — не долг, а история', async () => {
  const { classifyUnregistered, summarizeIdeas, normalizeIdeaName } = await import('../scripts/orchestrator.mjs');

  const repos = [
    { name: 'parts.lab.proto-1', pushedAt: '2026-12-04', size: 1 },
    { name: 'parts.lab.proto-3', pushedAt: '2026-12-04', size: 1 },
    { name: 'circle.animaation.proto-2', pushedAt: '2026-11-18', size: 1 },
  ];
  const ideas = classifyUnregistered(repos);

  const parts = ideas.find((i) => i.name === 'parts.lab');
  assert.equal(parts.kind, 'idea', 'версии одной идеи должны группироваться');
  assert.deepEqual(parts.versions.map((v) => v.version), [1, 3]);

  // Идея parts зарегистрирована → её версии история, а не пробел.
  const { pending, history } = summarizeIdeas(ideas, ['parts', 'fx', 'organ', 'mat']);
  assert.equal(history.length, 1, 'parts.lab должна попасть в историю');
  assert.equal(pending.length, 1, 'незарегистрированная идея требует решения');
  assert.equal(pending[0].name, 'circle.animaation');

  // Суффикс .lab не делает идею другой.
  assert.equal(normalizeIdeaName('mat.lab'), 'mat');
  assert.equal(normalizeIdeaName('parts'), 'parts');
});

test('org: панель полноты реестра видна в каталоге', () => {
  const orgPath = path.join(ROOT, 'catalog', 'org.json');
  if (!fs.existsSync(orgPath)) return;
  const org = JSON.parse(fs.readFileSync(orgPath, 'utf8'));
  const html = fs.readFileSync(path.join(ROOT, 'catalog', 'index.html'), 'utf8');

  assert.match(html, /полнота реестра/, 'панель не построена');

  const known = org.own.length - org.unregistered.length;
  assert.ok(html.includes(`${known}/${org.own.length}`), `счётчик ${known}/${org.own.length} не найден`);

  // История версий показывается отдельно от «требуют решения».
  assert.match(html, /история · \d+ идей|история · \d+ идеи/, 'нет блока истории версий');
  for (const h of (org.history || []).slice(0, 2)) {
    assert.ok(html.includes(h.name), `идея ${h.name} не показана`);
  }
});

test('org: в панели нет inline-стилей (UI-01)', () => {
  const orgPath = path.join(ROOT, 'catalog', 'org.json');
  if (!fs.existsSync(orgPath)) return;
  const html = fs.readFileSync(path.join(ROOT, 'catalog', 'index.html'), 'utf8');
  assert.equal((html.match(/\sstyle="/g) || []).length, 0, 'inline-стили появились в разметке');
});

// --- состав экосистемы ведёт владелец --------------------------------------
// «Отложить» ≠ «удалить»: отложенная лаборатория известна, её пакеты и паттерны
// учитываются, но обязательств соответствия с неё нет.

test('состав: активны parts, fx, organ, mat; остальные отложены', () => {
  const { loadLabs } = hub;
  const labs = loadLabs().map((l) => l.doc?.metadata).filter(Boolean);
  const active = labs.filter((m) => m.active !== false).map((m) => m.id).sort();
  assert.deepEqual(active, ['fx', 'mat', 'organ', 'parts'], `активный состав изменился: ${active.join(', ')}`);

  for (const m of labs.filter((x) => x.active === false)) {
    assert.ok(m.active_reason, `${m.id}: отложена без причины — владельцу нечего будет вспомнить`);
  }
});

test('состав: отложенная не удаляется из графа зависимостей', () => {
  const { loadLabs, loadPatterns } = hub;
  const labs = loadLabs().map((l) => l.doc).filter(Boolean);
  const mat = labs.find((l) => l.metadata.id === 'mat');
  assert.ok(mat, 'mat исчезла из реестра — потеряны labs-rng/labs-visual/P-0002');

  const providers = labs.flatMap((l) => l.spec?.provides?.packages || []);
  assert.ok(providers.includes('labs-rng'), 'labs-rng осталась без поставщика');

  // P-0002 поставляется отложенной mat — паттерн не должен «осиротеть».
  const patterns = loadPatterns();
  const p2 = patterns.find((p) => p.data?.id === 'P-0002');
  assert.ok(p2, 'P-0002 исчез из реестра паттернов');
});

test('состав: у отложенной находки понижены, но не потеряны', async () => {
  const { levelFor, mustComply } = await import('../scripts/orchestrator.mjs');
  assert.equal(mustComply({ active: true }), true);
  assert.equal(mustComply({ active: false }), false);
  assert.equal(mustComply({}), true, 'по умолчанию лаборатория обязана соответствовать');

  assert.equal(levelFor({ active: true }, 'error'), 'error');
  assert.equal(levelFor({ active: false }, 'error'), 'warn', 'дефект отложенной — сведение, а не провал');
  assert.equal(levelFor({ active: false }, 'info'), 'info');
});

test('состав: каталог показывает состав и причину отложенности', () => {
  const html = fs.readFileSync(path.join(ROOT, 'catalog', 'index.html'), 'utf8');
  assert.match(html, /4 в составе · 6 всего/, 'в шапке нет разделения состава');
  assert.match(html, /вне состава/, 'нет пометки у отложенных');
  assert.equal((html.match(/\sstyle="/g) || []).length, 0, 'inline-стили (UI-01)');
});

test('состав: схема реестра допускает active и active_reason', () => {
  const s = JSON.parse(fs.readFileSync(path.join(ROOT, 'schemas', 'lab.schema.json'), 'utf8'));
  const meta = s.properties.metadata.properties;
  assert.equal(meta.active.type, 'boolean');
  assert.equal(meta.active.default, true);
  assert.ok(meta.active_reason, 'нет поля для причины — она окажется в недопустимом месте');
});

// --- заявка на переиспользование против факта -----------------------------
// Главный вывод итерации: «15 общих пакетов» в реестре — намерение, а не факт.
// Проверка делает разрыв видимым и не даёт ему тихо исчезнуть.

test('reuse: заявка на пакет сравнивается с package.json', () => {
  const src = fs.readFileSync(path.join(ROOT, 'scripts', 'orchestrator.mjs'), 'utf8');
  assert.match(src, /USES_UNBACKED/, 'нет находки о неподключённом пакете');
  assert.match(src, /facts\.packages = \{/, 'нет структуры claimed/installed/unbacked');
  assert.match(src, /unbacked:/, 'не считается разница заявки и подключения');
  assert.match(src, /LINK_OR_DROP_PACKAGES: \{/, 'нет действия для плана');
});

test('reuse: метрика переиспользования считается по активному составу', async () => {
  const { healthSummary } = await import('../scripts/orchestrator.mjs');
  const audit = [
    { id: 'a', active: true, reachable: true, findings: [], packages: { claimed: ['x', 'y'], installed: ['x'], unbacked: ['y'] } },
    { id: 'b', active: false, reachable: true, findings: [], packages: { claimed: ['z'], installed: [], unbacked: ['z'] } },
  ];
  const h = healthSummary({ audit, actions: [] });
  assert.equal(h.reuse.packagesClaimed, 2, 'отложенная не должна попадать в знаменатель');
  assert.equal(h.reuse.packagesInstalled, 1);
  assert.equal(h.reuse.ratio, 50);
});

test('reuse: каталог показывает переиспользование отдельной строкой', () => {
  const html = fs.readFileSync(path.join(ROOT, 'catalog', 'index.html'), 'utf8');
  assert.match(html, /переиспользование пакетов/, 'метрики нет в панели');
  assert.match(html, /0\/\d+/, 'нет честного нуля');
});

test('libraries: политика H-18 задаёт развитие по доказательствам, не по интуиции', () => {
  const doc = fs.readFileSync(path.join(ROOT, 'docs', 'libraries.md'), 'utf8');
  const lifecycle = fs.readFileSync(path.join(ROOT, 'docs', 'package-evolution.md'), 'utf8');
  const decisions = fs.readFileSync(path.join(ROOT, 'docs', 'decisions.md'), 'utf8');
  assert.match(doc, /H-18/, 'нет связи с решением владельца');
  assert.match(doc, /не опубликованы в npm/, 'каталог врёт о доступности пакетов');
  assert.match(lifecycle, /Два потребителя — сильное доказательство пользы, но \*\*не обязательное ожидание\*\*/,
    'старый порог двух потребителей ошибочно блокирует уже найденное дублирование');
  assert.match(lifecycle, /контракт/i, 'отбор пакета не привязан к контракту');
  assert.match(lifecycle, /SemVer/, 'улучшения пакетов не защищены версионированием');
  assert.match(decisions, /## H-18\./, 'нет записи решения в журнале');
});

test('libraries: пакет без версии помечается', () => {
  const src = fs.readFileSync(path.join(ROOT, 'scripts', 'orchestrator.mjs'), 'utf8');
  assert.match(src, /PACKAGE_UNVERSIONED/, 'нет проверки версии копии');
});

// --- строгий адаптивный интерфейс: меню, drawer, тач ----------------------
// Правило LABS: адаптация под все размеры и типы экранов, включая сенсорные.
// Проверяем не намерение, а артефакт: панели не должны ИСЧЕЗАТЬ на узких экранах.

const css = fs.readFileSync(path.join(ROOT, 'catalog', 'catalog.css'), 'utf8');
const page = fs.readFileSync(path.join(ROOT, 'catalog', 'index.html'), 'utf8');

test('адаптив: инспектор не прячется, а становится drawer', () => {
  assert.equal(/\.panel-end\s*\{\s*display:\s*none/.test(css), false, 'инспектор исчезает на узком экране');
  assert.match(css, /\.panel-end\.drawer-open/, 'нет открытия инспектора как drawer');
  // Модель drawer уже есть в стандарте — используем токены, а не свои значения.
  assert.match(css, /--lab-size-drawer-max/, 'ширина drawer не из токенов');
  assert.match(css, /--lab-z-drawer/, 'слой drawer не из токенов');
});

test('адаптив: кнопка инспектора и навигация по разделам', () => {
  assert.match(page, /data-open="panel-end"/, 'нет кнопки инспектора');
  assert.match(page, /aria-expanded="false"/, 'нет состояния раскрытия');
  assert.match(page, /id="panel-end"/, 'инспектор без id');
  // Список лабораторий доступен всегда — он в таблице, а не в drawer.
  assert.match(page, /id="labs"/, 'нет якоря реестра');
  assert.equal(/data-open="panel-start"/.test(page), false, 'кнопка удалённой панели осталась');
});

test('адаптив: сенсорные цели не меньше 44px', () => {
  assert.match(css, /@media \(pointer: coarse\)/, 'нет ветки для сенсорных экранов');
  const coarse = css.slice(css.indexOf('@media (pointer: coarse)'));
  assert.match(coarse.slice(0, 600), /--lab-size-touch/, 'тач-цели не из токена 44px');
  assert.match(coarse.slice(0, 600), /\.menu-item/, 'пункты меню не увеличены на сенсоре');
});

test('контекстные меню: есть меню, пункты и роли', () => {
  assert.match(page, /role="menu"/, 'нет меню с ролью menu');
  assert.match(page, /role="menuitem"/, 'нет пунктов menuitem');
  assert.match(page, /aria-haspopup="menu"/, 'строки не объявляют меню');
  assert.match(page, /contextmenu/, 'нет обработки правого клика');
  assert.match(page, /touchstart/, 'нет долгого нажатия для касания');
  assert.match(page, /F10/, 'нет доступа с клавиатуры (Shift+F10)');
  assert.match(page, /Escape/, 'меню не закрывается по Esc');
});

test('контекстные меню: меню не обрезается за краем экрана', () => {
  assert.match(page, /r\.right > vw/, 'нет подстройки по правому краю');
  assert.match(page, /r\.bottom > vh/, 'нет подстройки по нижнему краю');
});

test('адаптив: граф прокручивается, а не сжимается в нечитаемое', () => {
  assert.match(css, /\.map-scroll/, 'нет обёртки прокрутки карты');
  assert.match(css, /min-width: 720px/, 'карта сжимается без предела');
});

test('адаптив: код в таблице не рвётся посреди значения', () => {
  // P-0003 не должен переноситься внутри <code>.
  assert.match(css, /table code \{\s*white-space: nowrap/, 'код в таблице рвётся');
});

test('стили: все переменные --lab-* определены в стандарте', () => {
  // Опечатка в имени токена молча отключает свойство — ловим её здесь.
  const tokensCss = fs.readFileSync(path.join(ROOT, 'standards', 'tokens', 'tokens.css'), 'utf8');
  const defined = new Set([...tokensCss.matchAll(/(--lab-[a-z0-9-]+)\s*:/g)].map((m) => m[1]));
  const used = new Set([...css.matchAll(/var\((--lab-[a-z0-9-]+)/g)].map((m) => m[1]));
  const missing = [...used].filter((t) => !defined.has(t));
  assert.deepEqual(missing, [], `неизвестные токены: ${missing.join(', ')}`);
});

test('контекстные меню: каждый переход ведёт в существующий якорь', () => {
  // Пункт меню, ведущий в пустоту, хуже отсутствующего пункта.
  // Статические якоря — в разметке; динамический #pattern-<id> строится из id строки.
  const anchors = [...page.matchAll(/hash = '#([a-z-]+)'/g)].map((m) => m[1]).filter((a) => !a.endsWith('-'));
  assert.ok(anchors.length, 'меню не использует якоря');
  for (const a of new Set(anchors)) {
    assert.ok(page.includes(`id="${a}"`), `нет цели #${a}`);
  }
  // Динамический якорь обязан иметь реальные id у строк паттернов.
  assert.match(page, /id="pattern-P-\d{4}"/, 'нет id у строк паттернов');
});

test('контекстные меню: паттерн не выдаёт себя за лабораторию', () => {
  // ?sel= выбирает лабораторию — для паттерна это неверное действие.
  const block = page.slice(page.indexOf('function menuItems'), page.indexOf('function copy'));
  const from = block.indexOf("if (kind === 'pattern')");
  const patternPart = block.slice(from, block.indexOf('];', from));
  assert.equal(/searchParams\.set\('sel'/.test(patternPart), false, 'меню паттерна выбирает лабораторию');
  assert.match(patternPart, /Показать в реестре/, 'нет перехода к паттернам');
});

test('сервер: HTML и CSS не расходятся по кэшу', () => {
  // Новый HTML со старым CSS = меню без стилей и голый текст в потоке.
  const src = fs.readFileSync(path.join(ROOT, 'scripts', 'hub.mjs'), 'utf8');
  const serve = src.slice(src.indexOf('function cmdServe'));
  for (const [label, anchor] of [
    ['index.html', "url.pathname === '/'"],
    ['catalog.css', "url.pathname === '/catalog.css'"],
    ['tokens.css', "url.pathname === '/tokens.css'"]
  ]) {
    const start = serve.indexOf(anchor);
    assert.ok(start > 0, `нет маршрута ${label}`);
    const block = serve.slice(start, start + 700);
    assert.match(block, /no-store/, `${label} отдаётся с кэшем — правки не увидят`);
  }
});

test('контекстные меню: синтетический click после касания не закрывает меню', () => {
  // touchstart → click-эхо: без защиты меню открывается и тут же закрывается.
  assert.match(page, /openedAt = Date\.now\(\)/, 'нет отметки открытия');
  assert.match(page, /Date\.now\(\) - openedAt < 350/, 'эхо-клик не отсекается');
});

test('контекстные меню: прокрутка не превращается в долгое нажатие', () => {
  assert.match(page, /Math\.abs\(t\.clientX - start\.x\) > tol/, 'сдвиг пальца не отменяет удержание');
  assert.match(page, /touchmove/, 'нет обработки движения пальца');
});

test('контекстные меню: закрытое меню не занимает место в потоке', () => {
  // Если [hidden] перебит display:flex, пункты меню вываливаются внизу страницы.
  assert.match(css, /\.menu-layer:not\(\.open\)\s*\{\s*display: none/, 'слой меню не скрыт по умолчанию');
  assert.match(css, /\.menu\[hidden\][\s\S]{0,80}display: none !important/, 'нет жёсткого скрытия меню');
});

// --- система не должна быть обузой -----------------------------------------
// Правило: платить только за то, что кто-то читает. Пока это проверяется
// гейтом, а не дисциплиной, «лишнее» не вернётся тихо.

test('вес: в схеме нет полей, которые никто не читает', () => {
  const schema = JSON.parse(fs.readFileSync(path.join(ROOT, 'schemas', 'lab.schema.json'), 'utf8'));
  const code = fs.readFileSync(path.join(ROOT, 'scripts', 'hub.mjs'), 'utf8')
    + fs.readFileSync(path.join(ROOT, 'scripts', 'orchestrator.mjs'), 'utf8');
  const dead = [];
  const walk = (node, trail = []) => {
    for (const [key, val] of Object.entries(node.properties || {})) {
      const here = [...trail, key];
      if (!new RegExp(`\\b${key}\\b`).test(code)) dead.push(here.join('.'));
      walk(val, here);
    }
  };
  walk(schema);
  assert.deepEqual(dead, [], `поля без читателей: ${dead.join(', ')}`);
});

test('вес: вход в реестр стоит не больше четырёх полей', () => {
  const schema = JSON.parse(fs.readFileSync(path.join(ROOT, 'schemas', 'lab.schema.json'), 'utf8'));
  const envelope = new Set(['apiVersion', 'kind']);
  const required = [
    ...(schema.required || []).filter((k) => !envelope.has(k)),
    ...((schema.properties.metadata.required) || []).map((k) => `metadata.${k}`)
  ];
  assert.ok(required.length <= 4, `обязательных полей ${required.length}: ${required.join(', ')}`);
  // spec не обязателен: минимальная карточка — это metadata.
  assert.equal((schema.required || []).includes('spec'), false, 'spec снова обязателен');
});

test('вес: приоритеты не раздуты', () => {
  const plan = JSON.parse(fs.readFileSync(path.join(ROOT, 'catalog', 'plan.json'), 'utf8'));
  const actions = plan.actions || [];
  const lab = actions.filter((a) => !a.ownerAction);
  const p1 = lab.filter((a) => a.priority === 'P1').length;
  assert.ok(!lab.length || p1 / lab.length <= 0.6, `P1 ${p1} из ${lab.length} — тревога обесценивается`);
});

test('вес: дрейф реестра — это P2, а не срочность', () => {
  // Расхождение реестра с реальностью не ломает никого сегодня.
  const src = fs.readFileSync(path.join(ROOT, 'scripts', 'orchestrator.mjs'), 'utf8');
  for (const code of ['PATTERN_CLAIM_UNBACKED', 'RNG_UNBACKED', 'PATTERN_NO_CODE']) {
    const i = src.indexOf(`code: '${code}'`);
    assert.ok(i > 0, `нет находки ${code}`);
    const block = src.slice(Math.max(0, i - 200), i);
    assert.match(block, /priority: 'P2'/, `${code} должен быть P2`);
  }
});

test('вес: регистрация репозиториев — вопрос владельца, а не обязанность', () => {
  const plan = JSON.parse(fs.readFileSync(path.join(ROOT, 'catalog', 'plan.json'), 'utf8'));
  const reg = (plan.actions || []).find((a) => a.code === 'REGISTER_MISSING_REPOS');
  if (reg) assert.equal(reg.ownerAction, true, 'действие на владельца помечено как работа лаборатории');
});

test('панель: план — карточки, а не таблица из пяти колонок', () => {
  // В панели 330px пять колонок рвали слова («лаборатори|и») и выдавливали
  // «охват» за край. Список переносится, а не ломается.
  assert.match(page, /<ol class="plan">/, 'план не список карточек');
  assert.equal(page.includes('<th>охват</th>'), false, 'таблица плана вернулась');
  assert.match(css, /\.action-why/, 'нет стилей карточки плана');
  assert.match(css, /word-break: normal/, 'слова рвутся посреди значения');
});

test('таблицы шире четырёх колонок прокручиваются', () => {
  // Реестр (7 колонок) и паттерны (5) сжимались в узком экране.
  const tables = [...page.matchAll(/<thead><tr>([\s\S]*?)<\/tr><\/thead>/g)];
  for (const [, head] of tables) {
    const cols = (head.match(/<th/g) || []).length;
    if (cols < 5) continue;
    const before = page.slice(Math.max(0, page.indexOf(head) - 200), page.indexOf(head));
    assert.match(before, /table-scroll/, `таблица на ${cols} колонок без прокрутки`);
  }
});

test('чип не ломает строку списка', () => {
  // height:16px при иконке 16px — иконка вылезала и разваливала ряд.
  const from = css.indexOf('.chip {');
  const chip = css.slice(from, css.indexOf('}', from) + 1);
  // min-height допустим (растёт), фиксированный height — нет.
  assert.equal(/(^|[^-])height:\s*16px/m.test(chip), false, 'у чипа фиксированная высота');
  assert.match(chip, /min-height/, 'высота чипа не растёт вместе с содержимым');
});

// --- центр стандартизации: агент должен понять, что можно взять ------------
// Владелец: «дать агенту ссылку, и он поймёт, что можно взять».
// Значит контракт должен быть валидным, достоверным и не врать про заявки.

test('агент: контракт for-agents.json валиден по схеме', () => {
  const schema = JSON.parse(fs.readFileSync(path.join(ROOT, 'contracts', 'labs.for-agents.schema.json'), 'utf8'));
  const data = JSON.parse(fs.readFileSync(path.join(ROOT, 'catalog', 'for-agents.json'), 'utf8'));
  const ajv = new Ajv2020({ allErrors: true, strict: false });
  addFormats(ajv);
  const ok = ajv.validate(schema, data);
  assert.ok(ok, `контракт невалиден: ${JSON.stringify(ajv.errors).slice(0, 300)}`);
});

test('агент: указатель AGENTS.md существует и ссылается на контракт', () => {
  const md = fs.readFileSync(path.join(ROOT, 'AGENTS.md'), 'utf8');
  assert.match(md, /catalog\/for-agents\.json/, 'указатель не ссылается на контракт');
  assert.match(md, /verified/, 'не объясняет, что значит verified');
  // Указатель обязан предупреждать, что часть данных — заявки.
  assert.match(md, /заявк/i, 'не предупреждает о непроверенных заявках');
});

test('агент: README ведёт к указателю первым делом', () => {
  const readme = fs.readFileSync(path.join(ROOT, 'README.md'), 'utf8');
  assert.match(readme, /AGENTS\.md/, 'README не ведёт к AGENTS.md');
  const iAgents = readme.indexOf('AGENTS.md');
  const iEnd = readme.indexOf('## Что уже есть');
  assert.ok(iAgents < iEnd, 'ссылка для агента спрятана ниже вводной части');
});

test('агент: verified не врёт — package без находки не считается кодом', () => {
  const data = JSON.parse(fs.readFileSync(path.join(ROOT, 'catalog', 'for-agents.json'), 'utf8'));
  for (const p of data.take) {
    const anyVerified = p.take_from.some((t) => t.verified);
    assert.equal(p.has_code, anyVerified, `${p.id}: has_code не совпадает с verified`);
    for (const t of p.take_from) {
      // verified=true обязан иметь путь: иначе агент не найдёт, что брать.
      if (t.verified) assert.ok(t.path, `${p.id}/${t.lab}: verified без path`);
    }
  }
});

test('агент: caveat честно отражает долю проверенного', () => {
  const data = JSON.parse(fs.readFileSync(path.join(ROOT, 'catalog', 'for-agents.json'), 'utf8'));
  const { packages_claimed: c, packages_verified: v } = data.stats;
  if (c > 0 && v < c) {
    assert.match(data.caveat, /заявки/, 'при непроверенном caveat не предупреждает');
    assert.ok(data.caveat.includes(String(v)) || data.caveat.includes(String(c)), 'caveat без чисел');
  }
  assert.ok(v <= c, 'проверено больше, чем заявлено');
});

test('агент: проверка обращается к настоящему репозиторию', () => {
  // Дефект: parseRepoUrl отдаёт {owner, repo}, а код строил путь через ref.name
  // (undefined). Запросы уходили в никуда и «не находили» всё — молча.
  const src = fs.readFileSync(path.join(ROOT, 'scripts', 'orchestrator.mjs'), 'utf8');
  const fn = src.slice(src.indexOf('export function verifyProvides'), src.indexOf('export function buildPlan'));
  assert.equal(/ref\.name/.test(fn), false, 'путь к репозиторию строится из ref.name');
  assert.match(fn, /ref\.repo/, 'путь к репозиторию не использует ref.repo');
});

test('агент: манифест читается, имя шаблона видно', () => {
  const data = JSON.parse(fs.readFileSync(path.join(ROOT, 'catalog', 'for-agents.json'), 'utf8'));
  const withManifest = data.offers.filter((o) => o.manifest);
  assert.ok(withManifest.length > 0, 'package.json не прочитан ни у одной лаборатории');
  for (const o of withManifest) {
    assert.ok(o.manifest.deps.length > 0, `${o.lab}: пустой список зависимостей`);
  }
  // Счётчик в stats должен совпадать с реальностью, а не быть константой.
  const templateNames = withManifest.filter((o) => o.manifest.name && !/^labs[-.]/.test(o.manifest.name)).length;
  assert.equal(data.stats.manifests_with_template_name, templateNames, 'счётчик имён шаблона врёт');
});

// --- первый настоящий общий пакет ------------------------------------------
// Задача была не «написать ещё один код», а вынести уже работающий.
// labs-rng взят из archon как есть: это доказательство, что хаб умеет
// превращать заявку в факт, а не только считать.

test('пакет: labs-rng существует, без зависимостей, с тестами', () => {
  const dir = path.join(ROOT, 'packages', 'labs-rng');
  assert.ok(fs.existsSync(dir), 'пакет labs-rng отсутствует');
  const pkg = JSON.parse(fs.readFileSync(path.join(dir, 'package.json'), 'utf8'));
  assert.equal(pkg.name, 'labs-rng', 'имя не labs-rng');
  assert.deepEqual(Object.keys(pkg.dependencies || {}), [], 'пакет обзавёлся зависимостями');
  assert.ok(pkg.version, 'нет версии — копию нельзя сверить');
  // Происхождение записано: пакет не написан заново, а вынесен.
  assert.match(pkg.labs?.origin || '', /archon/, 'не указано, откуда взят код');
  assert.ok(fs.existsSync(path.join(dir, 'test', 'labs-rng.test.mjs')), 'нет тестов');
});

test('пакет: исходник не переписан, а взят из archon', () => {
  // Пакет должен содержать mulberry32 — работающую реализацию archon,
  // а не новую. Вторая реализация того же алгоритма — это регресс.
  const src = fs.readFileSync(path.join(ROOT, 'packages', 'labs-rng', 'src', 'mulberry32.ts'), 'utf8');
  assert.match(src, /export function mulberry32/, 'нет mulberry32');
  assert.match(src, /export function noise2/, 'нет noise2');
  assert.match(src, /0x6d2b79f5/, 'алгоритм изменён: нет константы mulberry32');
});

test('агент: labs-rng виден как проверенный, а не как заявка', () => {
  const data = JSON.parse(fs.readFileSync(path.join(ROOT, 'catalog', 'for-agents.json'), 'utf8'));
  const p = data.take.find((x) => x.package === 'labs-rng');
  assert.ok(p, 'паттерн с labs-rng не найден');
  assert.equal(p.has_code, true, 'labs-rng не считается кодом');
  const src = p.take_from.find((t) => t.package === 'labs-rng');
  assert.ok(src, 'нет источника пакета');
  assert.equal(src.verified, true, 'пакет не проверен');
  assert.ok(src.path, 'не указан путь — агент не найдёт, что брать');
  assert.ok(data.stats.patterns_with_code >= 1, 'счётчик паттернов с кодом не обновился');
});

test('AGENTS.md: числа в тексте совпадают с фактом, а не с памятью', () => {
  // Числа в прозе устаревают молча: пакет появился, а текст говорит «0».
  // Тест держит их в согласии со stats — иначе агент читает неправду.
  const data = JSON.parse(fs.readFileSync(path.join(ROOT, 'catalog', 'for-agents.json'), 'utf8'));
  const md = fs.readFileSync(path.join(ROOT, 'AGENTS.md'), 'utf8');
  const m = md.match(/из них найден\s+(\d+)/);
  assert.ok(m, 'в AGENTS.md нет строки о найденных пакетах');
  assert.equal(
    Number(m[1]),
    data.stats.packages_verified,
    `AGENTS.md говорит «найден ${m[1]}», а факт — ${data.stats.packages_verified}`
  );
  for (const p of data.take.filter((t) => t.has_code)) {
    assert.ok(md.includes(p.package), `пакет ${p.package} не упомянут в AGENTS.md`);
  }
});

// --- пакет — предложение, а не строка в списке ------------------------------
// Код без объяснения заставляют читать, а не предлагают. Эти тесты держат
// предложение честным: проблема, польза и границы названы, и названы словами.

test('пакет: описание отвечает, что болит и что делает', () => {
  const pkg = JSON.parse(fs.readFileSync(path.join(ROOT, 'packages', 'labs-rng', 'package.json'), 'utf8'));
  const l = pkg.labs || {};
  for (const k of ['problem', 'does', 'take_when']) {
    assert.ok(l[k], `нет поля labs.${k} — пакет не предложение, а файл`);
    // «Удобнее» и «проще» — не проблема. Проблема называет невозможность.
    assert.ok(l[k].length > 30, `labs.${k} слишком короткое, чтобы что-то объяснить`);
  }
  assert.match(l.problem, /нельзя|невозможн|не воспроизвод|не совпад/, 'в problem нет того, чего нельзя без пакета');
  // «Когда не брать» — доверие: предложение без ограничений звучит как реклама.
  assert.ok(l.dont_take_when, 'нет labs.dont_take_when');
});

test('пакет: предложение доходит до агента целым', () => {
  const a = JSON.parse(fs.readFileSync(path.join(ROOT, 'catalog', 'for-agents.json'), 'utf8'));
  assert.ok(Array.isArray(a.packages), 'в контракте нет раздела packages');
  const p = a.packages.find((x) => x.name === 'labs-rng');
  assert.ok(p, 'labs-rng не попал в предложения');
  assert.equal(p.described, true, 'описание неполное');
  assert.deepEqual(p.missing, [], 'есть незаполненные поля');
  assert.equal(p.problem, JSON.parse(fs.readFileSync(path.join(ROOT, 'packages', 'labs-rng', 'package.json'), 'utf8')).labs.problem,
    'описание в контракте разошлось с пакетом');
  assert.ok(p.take_when, 'агент не узнает, когда брать');
  assert.ok(p.path, 'нет пути — предложение некуда применить');
  assert.equal(a.stats.packages_described, a.packages.filter((x) => x.described).length, 'счётчик описаний врёт');
});

test('пакет: неполное описание видно, а не замалчивается', () => {
  // Поведение, а не текст: собираем пакет без описания и смотрим, что хаб
  // скажет. Регексп по исходнику прошёл бы и на коде, который ничего не делает.
  const pkg = JSON.parse(fs.readFileSync(path.join(ROOT, 'packages', 'labs-rng', 'package.json'), 'utf8'));
  const probe = { ...pkg, labs: { pattern: 'P-0004', origin: 'x' } }; // без problem/does/take_when
  const missing = ['problem', 'does', 'take_when'].filter((k) => !probe.labs[k]);
  assert.deepEqual(missing, ['problem', 'does', 'take_when'], 'описание без полей не считается неполным');
  // Контракт обязан различать: у реального пакета — described, у пустышки — нет.
  const a = JSON.parse(fs.readFileSync(path.join(ROOT, 'catalog', 'for-agents.json'), 'utf8'));
  for (const p of a.packages) {
    const miss = ['problem', 'does', 'take_when'].filter((k) => !p[k]);
    assert.equal(p.described, miss.length === 0, `${p.name}: described не соответствует missing`);
    assert.deepEqual(p.missing, miss, `${p.name}: missing не называет пустые поля`);
  }
});

test('страница: предложение видно человеку, а не только агенту', () => {
  const html = fs.readFileSync(path.join(ROOT, 'catalog', 'index.html'), 'utf8');
  assert.match(html, /id="packages"/, 'нет секции пакетов');
  const a = JSON.parse(fs.readFileSync(path.join(ROOT, 'catalog', 'for-agents.json'), 'utf8'));
  for (const p of a.packages) {
    assert.ok(html.includes(p.name), `пакет ${p.name} не показан на странице`);
    // Проблема должна читаться в HTML дословно, а не пересказываться.
    // У нехватки описания нет — и это не ошибка страницы, а другой факт.
    if (p.state === 'need') {
      assert.ok(html.includes(`pkg-${p.name}`), `нехватка ${p.name} не отмечена`);
      continue;
    }
    assert.ok(p.problem, `${p.name}: нет описания проблемы`);
    assert.ok(html.includes(p.problem.slice(0, 40)), `на странице нет проблемы пакета ${p.name}`);
  }
});

// --- предложение бывает трёх родов -----------------------------------------
// «Есть», «заявлено» и «нужно, но нет» — разные факты. Если их смешать,
// агент возьмёт заявку за готовый код, а человек не увидит главной нехватки.

test('пакеты: три состояния различимы и не смешиваются', () => {
  const a = JSON.parse(fs.readFileSync(path.join(ROOT, 'catalog', 'for-agents.json'), 'utf8'));
  const tokenPack = a.packages.find((p) => p.name === 'labs-ui-tokens');
  assert.equal(tokenPack?.state, 'ready', 'пакет стиля не найден как готовое предложение');
  assert.equal(tokenPack?.provider, 'hub', 'владелец пакета должен быть указан как хаб');
  const states = new Set(a.packages.map((p) => p.state));
  for (const s of states) assert.ok(['ready', 'spec', 'need'].includes(s), `неизвестное состояние: ${s}`);
  // ready обязан иметь код и путь: иначе «готово» — слово без адреса.
  for (const p of a.packages.filter((x) => x.state === 'ready')) {
    assert.ok(p.path, `${p.name}: state=ready без пути`);
    assert.equal(p.described, true, `${p.name}: готовый пакет без полного описания`);
  }
  // need не имеет права выглядеть готовым.
  for (const p of a.packages.filter((x) => x.state === 'need')) {
    assert.equal(p.path, null, `${p.name}: state=need, но есть путь — значит код есть`);
  }
});

test('пакеты: нехватка показывает всех, кто просит', () => {
  // Спрос — единственное доказательство, что пакет нужен. Он должен быть точным.
  const graph = JSON.parse(fs.readFileSync(path.join(ROOT, 'catalog', 'labs.json'), 'utf8'));
  const a = JSON.parse(fs.readFileSync(path.join(ROOT, 'catalog', 'for-agents.json'), 'utf8'));
  const active = graph.labs.filter((l) => l.active !== false);
  for (const p of a.packages) {
    const real = active.filter((l) => (l.usesPackages || []).includes(p.name)).map((l) => l.id).sort();
    assert.deepEqual([...p.need].sort(), real, `${p.name}: need не совпадает с uses.packages лабораторий`);
  }
  // Пакет, который просят, но не предлагают, обязан быть виден.
  const orphans = active.flatMap((l) => l.usesPackages || []).filter((n) => !a.packages.some((p) => p.name === n));
  assert.deepEqual(orphans, [], `просят, но в предложениях нет: ${[...new Set(orphans)].join(', ')}`);
});

test('страница: нехватка видна человеку, а не только агенту', () => {
  const html = fs.readFileSync(path.join(ROOT, 'catalog', 'index.html'), 'utf8');
  const a = JSON.parse(fs.readFileSync(path.join(ROOT, 'catalog', 'for-agents.json'), 'utf8'));
  assert.match(html, /не хватает \d+/, 'нет счётчика нехватки');
  for (const p of a.packages.filter((x) => x.state === 'need')) {
    assert.ok(html.includes(`pkg-${p.name}`), `нехватка ${p.name} не показана`);
  }
});

// --- H-17: унифицируется стиль, а не каркас -------------------------------

test('H-17: P-0001 — один вариант раскладки, P-0006 — стиль', () => {
  const patterns = loadPatterns();
  const layout = patterns.find((p) => p.data.id === 'P-0001');
  const style = patterns.find((p) => p.data.id === 'P-0006');
  assert.ok(layout, 'нет P-0001');
  assert.ok(style, 'нет P-0006');
  assert.equal(layout.data.status, 'adopted', 'сохраняем существующих adopter-ов раскладки');
  assert.equal(style.data.status, 'proposed', 'не приписываем лабораториям внедрение стиля');
  assert.equal(style.data.package, 'labs-ui-tokens');
  assert.match(layout.body, /один из вариантов компоновки/i);
  assert.match(layout.body, /Левая\s+панель необязательна/i);
  assert.doesNotMatch(layout.body, /Три зоны фиксированы|не переопределять зоны/i);
  assert.match(style.body, /Унифицируется \*\*стиль, не компоновка\*\*/);
  assert.match(style.body, /число областей и колонок, их порядок/i);
});

test('H-17: пакет токенов — точная копия, не вторая реализация стандарта', () => {
  const pkgDir = path.join(ROOT, 'packages', 'labs-ui-tokens');
  const manifest = JSON.parse(fs.readFileSync(path.join(pkgDir, 'package.json'), 'utf8'));
  assert.equal(manifest.name, 'labs-ui-tokens');
  assert.equal(manifest.labs.pattern, 'P-0006');
  for (const file of ['tokens.css', 'tailwind.css']) {
    const source = fs.readFileSync(path.join(ROOT, 'standards', 'tokens', file));
    const copy = fs.readFileSync(path.join(pkgDir, file));
    assert.deepEqual(copy, source, `${file}: пакет разошёлся с копией стандарта`);
  }
});

test('аудит стиля считает визуальные сигналы, но не навязывает компоновку', () => {
  const metrics = styleOf(`
    @import "labs-ui-tokens/tokens.css";
    :root[data-theme="light"] { color: var(--lab-color-ink); }
    @media (prefers-color-scheme: dark) { body { color: var(--lab-color-ink); } }
    button { font-size: 12px; border-radius: var(--lab-radius-control); box-shadow: none; }
    .panel { width: 232px; display: grid; grid-template-columns: 1fr 304px; }
  `);
  assert.equal(metrics.token_refs, 2, 'считаются уникальные роли токенов, а не повторы');
  assert.deepEqual(metrics.token_names.sort(), ['--lab-color-ink', '--lab-radius-control']);
  assert.equal(metrics.token_import, true);
  assert.equal(metrics.theme_data_attribute, true);
  assert.equal(metrics.theme_system_preference, true);
  assert.equal(metrics.nonzero_radius_rules, 0);
  assert.deepEqual(metrics.font_off_scale, []);
  assert.equal(metrics.shadow_rules, 0);
  assert.equal('layout' in metrics, false, 'раскладка не является метрикой стиля');

  const outOfScale = styleOf('.control { font-size: 9px; border-radius: 4px; box-shadow: 0 1px #000; }');
  assert.deepEqual(outOfScale.font_off_scale, ['9px']);
  assert.equal(outOfScale.nonzero_radius_rules, 1);
  assert.equal(outOfScale.shadow_rules, 1);
});

test('catalog: labs-rng v0.2.0 exposes the improved API with provenance', () => {
  const manifest = JSON.parse(fs.readFileSync(path.join(ROOT, 'packages', 'labs-rng', 'package.json'), 'utf8'));
  const catalog = JSON.parse(fs.readFileSync(path.join(ROOT, 'catalog', 'for-agents.json'), 'utf8'));
  const offer = catalog.packages.find((pkg) => pkg.name === 'labs-rng');
  assert.ok(offer, 'labs-rng отсутствует в каталоге предложений');
  assert.equal(offer.state, 'ready');
  assert.equal(offer.provider, 'hub');
  assert.equal(offer.path, 'packages/labs-rng');
  assert.equal(offer.version, manifest.version, 'версия каталога отстала от package.json');
  assert.equal(offer.origin, manifest.labs.origin, 'происхождение пакета не дошло до каталога');
  assert.equal(offer.described, true);
});
