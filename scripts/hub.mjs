#!/usr/bin/env node
// LABS Hub CLI — validate / doctor / build / check / new / serve
// Зависимости: js-yaml, ajv, ajv-formats. Node >= 20.
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import { fileURLToPath } from 'node:url';
import yaml from 'js-yaml';
import Ajv2020 from 'ajv/dist/2020.js';
import addFormats from 'ajv-formats';
import {
  ghAvailable,
  auditLab,
  buildPlan,
  healthSummary,
  executePlan,
  scanOrganization,
  classifyUnregistered,
  summarizeIdeas,
  verifyProvides,
  auditStyles,
  localPackages,
} from './orchestrator.mjs';
import { buildSyncPlan, normalizeSnapshot, validateSnapshot, exitCodeFor } from './sync-plan.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const DIRS = {
  root: ROOT,
  standards: path.join(ROOT, 'standards'),
  labs: path.join(ROOT, 'registry', 'labs'),
  patterns: path.join(ROOT, 'patterns'),
  contracts: path.join(ROOT, 'contracts'),
  schemas: path.join(ROOT, 'schemas'),
  catalog: path.join(ROOT, 'catalog'),
};

const C = {
  red: (s) => `\x1b[31m${s}\x1b[0m`,
  green: (s) => `\x1b[32m${s}\x1b[0m`,
  yellow: (s) => `\x1b[33m${s}\x1b[0m`,
  dim: (s) => `\x1b[2m${s}\x1b[0m`,
  bold: (s) => `\x1b[1m${s}\x1b[0m`,
};

const TAG = { error: C.red('ERR '), warning: C.yellow('WARN'), info: C.dim('INFO') };

function readJson(p) {
  return JSON.parse(fs.readFileSync(p, 'utf8'));
}

/**
 * js-yaml превращает дату без кавычек в объект Date. Это нормальный YAML,
 * поэтому приводим даты обратно к 'YYYY-MM-DD' — писать кавычки в реестре
 * руками не нужно.
 */
function normalizeDates(value) {
  if (value instanceof Date) return value.toISOString().slice(0, 10);
  if (Array.isArray(value)) return value.map(normalizeDates);
  if (value && typeof value === 'object') {
    const out = {};
    for (const [k, v] of Object.entries(value)) out[k] = normalizeDates(v);
    return out;
  }
  return value;
}

/** Разбор front matter: ------ yaml ------ body */
export function splitFrontMatter(text) {
  const m = text.match(/^---\r?\n([\s\S]*?)\r?\n---\r?\n([\s\S]*)$/);
  if (!m) return { data: null, body: text };
  return { data: yaml.load(m[1]), body: m[2] };
}

export function loadLabs() {
  if (!fs.existsSync(DIRS.labs)) return [];
  return fs
    .readdirSync(DIRS.labs)
    .filter((f) => /\.ya?ml$/.test(f))
    .sort()
    .map((f) => {
      const file = path.join(DIRS.labs, f);
      return {
        file,
        rel: path.relative(ROOT, file),
        doc: normalizeDates(yaml.load(fs.readFileSync(file, 'utf8'))),
      };
    });
}

// Раздел карточки паттерна как текст: заявка на пакет не имеет package.json,
// поэтому её описание живёт в том же месте, что и описание приёма.
function section(body, title) {
  const m = body.match(new RegExp(`^## ${title}\\s*\\n([\\s\\S]*?)(?=^## |$)`, 'm'));
  return m ? m[1].trim() : null;
}

export function loadPatterns() {
  if (!fs.existsSync(DIRS.patterns)) return [];
  return fs
    .readdirSync(DIRS.patterns)
    .filter((f) => f.endsWith('.md') && !f.startsWith('_'))
    .sort()
    .map((f) => {
      const file = path.join(DIRS.patterns, f);
      const { data, body } = splitFrontMatter(fs.readFileSync(file, 'utf8'));
      return { file, rel: path.relative(ROOT, file), data: normalizeDates(data), body };
    });
}

function makeAjv() {
  const ajv = new Ajv2020({ allErrors: true, strict: false });
  addFormats(ajv);
  return ajv;
}

function fmtAjvErrors(errs) {
  return (errs || []).map((e) => `${e.instancePath || '/'} ${e.message}`.trim());
}

const TODAY = new Date().toISOString().slice(0, 10);

/** Версия стандарта, на которую опирается хаб (из standards/manifest.json). */
const MANIFEST_VERSION = (() => {
  try {
    return readJson(path.join(ROOT, 'standards', 'manifest.json')).version;
  } catch {
    return null;
  }
})();
const daysUntil = (date) => Math.round((new Date(date + 'T00:00:00Z') - new Date(TODAY + 'T00:00:00Z')) / 86400000);

/** Полная проверка реестра. Возвращает {errors, warnings, info, graph}. */
export function validate() {
  const errors = [];
  const warnings = [];
  const info = [];
  const ajv = makeAjv();

  const labSchema = ajv.compile(readJson(path.join(DIRS.schemas, 'lab.schema.json')));
  const patternSchema = ajv.compile(readJson(path.join(DIRS.schemas, 'pattern.schema.json')));

  // --- контракты форматов (общие схемы обмена) ---
  const contracts = fs.existsSync(DIRS.contracts)
    ? fs.readdirSync(DIRS.contracts).filter((f) => f.endsWith('.schema.json'))
    : [];
  for (const c of contracts) {
    try {
      readJson(path.join(DIRS.contracts, c));
      info.push(`контракт ${c} — валидный JSON Schema`);
    } catch (e) {
      errors.push(`контракт ${c}: ${e.message}`);
    }
  }

  // --- лаборатории ---
  const labs = loadLabs();
  const ids = new Map();
  for (const { rel, doc } of labs) {
    if (!doc) {
      errors.push(`${rel}: пустой или невалидный YAML`);
      continue;
    }
    if (!labSchema(doc)) {
      for (const msg of fmtAjvErrors(labSchema.errors)) errors.push(`${rel}: ${msg}`);
      continue;
    }
    const id = doc.metadata.id;
    if (ids.has(id)) {
      errors.push(`${rel}: дубликат id «${id}» (уже занят в ${ids.get(id)})`);
    } else {
      ids.set(id, rel);
    }
    const rb = doc.metadata.review_by;
    if (rb) {
      const d = daysUntil(rb);
      if (d < 0) warnings.push(`${rel}: ревью просрочено на ${-d} дн. — лаборатория «заросла»`);
      else if (d <= 30) warnings.push(`${rel}: ревью через ${d} дн.`);
    } else {
      warnings.push(`${rel}: не задан review_by — лаборатория без срока пересмотра`);
    }
  }

  // --- паттерны ---
  const patterns = loadPatterns();
  const pids = new Map();
  for (const { rel, data } of patterns) {
    if (!data) {
      errors.push(`${rel}: нет YAML front matter`);
      continue;
    }
    if (!patternSchema(data)) {
      for (const msg of fmtAjvErrors(patternSchema.errors)) errors.push(`${rel}: ${msg}`);
      continue;
    }
    if (pids.has(data.id)) errors.push(`${rel}: дубликат id «${data.id}»`);
    else pids.set(data.id, { rel, data });
    const d = daysUntil(data.review_by);
    if (d < 0) warnings.push(`${rel}: ревью паттерна просрочено на ${-d} дн.`);
    if (data.status === 'adopted' && data.maturity === 'experiment') {
      warnings.push(`${rel}: adopted, но maturity=experiment — преждевременно принят`);
    }
    if (data.superseded_by && data.status !== 'deprecated') {
      warnings.push(`${rel}: есть superseded_by, но status=${data.status}`);
    }
  }

  // --- ссылки графа ---
  for (const { rel, doc } of labs) {
    if (!doc?.metadata) continue;
    const u = doc.spec?.uses || {};
    for (const p of u.patterns || []) {
      if (!pids.has(p)) errors.push(`${rel}: uses.patterns ссылается на несуществующий ${p}`);
    }
    for (const p of doc.spec?.provides?.patterns || []) {
      if (!pids.has(p)) errors.push(`${rel}: provides.patterns ссылается на несуществующий ${p}`);
    }
  }

  // --- сироты и «одна общая единица — один владелец» ---
  const adopters = new Map();
  const providers = new Map();
  // Хаб — тоже поставщик: пакет в packages/ хаба даёт паттерн другим,
  // даже пока ни одна лаборатория его не забрала. Иначе реализация есть,
  // а «предоставляет» — нет, и предупреждение врёт.
  for (const lp of localPackages(ROOT)) {
    if (!lp.pattern) continue;
    if (!providers.has(lp.pattern)) providers.set(lp.pattern, []);
    if (!providers.get(lp.pattern).includes('hub')) providers.get(lp.pattern).push('hub');
  }
  for (const { doc } of labs) {
    for (const p of doc?.spec?.uses?.patterns || []) {
      if (!adopters.has(p)) adopters.set(p, []);
      adopters.get(p).push(doc.metadata.id);
    }
    for (const p of doc?.spec?.provides?.patterns || []) {
      if (!providers.has(p)) providers.set(p, []);
      providers.get(p).push(doc.metadata.id);
    }
  }
  for (const [pid, { rel, data }] of pids) {
    const n = (adopters.get(pid) || []).length;
    if (n === 0 && data.status === 'adopted') {
      warnings.push(`${rel}: принят (adopted), но нет ни одного adopter-а — паттерн-призрак`);
    }
    if (n === 0 && data.status === 'proposed') {
      info.push(`${rel}: гипотеза без adopter-ов — нормально для proposed`);
    }
    if (n > 3 && data.maturity === 'experiment') {
      warnings.push(`${rel}: ${n} adopters, а maturity=experiment — пора повышать`);
    }
    if (n >= 2 && data.maturity === 'experiment') {
      info.push(`${rel}: ${n} adopters — кандидат на emerging`);
    }
    const prov = providers.get(pid) || [];
    if (prov.length === 0) warnings.push(`${rel}: никто не provides ${pid} — паттерн описан, но код у него нигде`);
    if (prov.length > 1) warnings.push(`${rel}: ${pid} предоставляют несколько лабораторий (${prov.join(', ')}) — конкурирующие реализации`);
  }

  // --- события: ссылки публикация/подписка ---
  const published = new Map();
  for (const { doc } of labs) {
    for (const e of doc?.spec?.interfaces?.events?.publishes || []) {
      if (!published.has(e)) published.set(e, []);
      published.get(e).push(doc.metadata.id);
    }
  }
  for (const { rel, doc } of labs) {
    for (const e of doc?.spec?.interfaces?.events?.subscribes || []) {
      if (!published.has(e)) {
        warnings.push(`${rel}: подписка на «${e}», но никто его не публикует`);
      }
    }
  }

  // --- манифест стандарта: дословная копия ---
  const mirror = path.join(ROOT, 'standards');
  if (!fs.existsSync(mirror)) {
    errors.push('нет каталога standards/ — дословной копии стандарта из Drive (источник истины)');
  } else if (!fs.existsSync(path.join(mirror, 'manifest.json'))) {
    warnings.push('standards/manifest.json отсутствует — нельзя проверить, что копия совпадает с Drive');
  } else {
    let manifest;
    try {
      manifest = readJson(path.join(mirror, 'manifest.json'));
    } catch {
      manifest = null;
    }
    if (manifest) {
      const files = Object.keys(manifest.files || {});
      const missing = files.filter((f) => !fs.existsSync(path.join(mirror, f)));
      const drifted = [];
      for (const f of files) {
        const full = path.join(mirror, f);
        if (!fs.existsSync(full)) continue;
        const h = crypto.createHash('sha256').update(fs.readFileSync(full)).digest('hex');
        if (manifest.files[f] && h !== manifest.files[f]) drifted.push(f);
      }
      if (missing.length) {
        warnings.push(`standards/: отсутствуют ${missing.length} файлов из manifest.json — копия неполная (см. docs/sync.md)`);
      }
      // Сверка с фактическим Drive (если сделана) отделяет «копия неверна» от
      // «манифест устарел» — это разные диагнозы и разные адресаты.
      let driveChecked = null;
      const integPath = path.join(DIRS.catalog, 'standards-integrity.json');
      if (fs.existsSync(integPath)) {
        try {
          const integ = readJson(integPath);
          if (integ.schema === 'labs.standards-integrity/1') driveChecked = integ;
        } catch {
          driveChecked = null;
        }
      }
      const verified = files.length - missing.length - drifted.length;
      if (drifted.length) {
        if (driveChecked && driveChecked.byteIdenticalToDrive === files.length) {
          warnings.push(
            `standards/: копия верна Drive (${driveChecked.byteIdenticalToDrive}/${files.length} по MD5), но ${drifted.length} записей манифеста устарели — пересчитать manifest.json в Drive (${drifted.slice(0, 3).join(', ')}${drifted.length > 3 ? '…' : ''})`
          );
        } else {
          warnings.push(
            `standards/: ${drifted.length} файл(ов) расходятся с манифестом — копия правилась или манифест устарел (${drifted.slice(0, 3).join(', ')}${drifted.length > 3 ? '…' : ''})`
          );
        }
      }
      info.push(
        `standards/: стандарт ${manifest.standard} v${manifest.version} · ${verified}/${files.length} совпадают с манифестом` +
          (driveChecked ? ` · ${driveChecked.byteIdenticalToDrive}/${files.length} сверены с Drive по MD5` : '')
      );
    }
  }

  // --- ICON-01: только lucide, никаких эмодзи -----------------------------
  // Проверяем не намерение, а артефакт: собранный каталог и его исходники.
  // Эмодзи в UI-файле — это всегда либо иконка, либо маркер статуса; оба
  // случая запрещены: эмодзи не наследуют цвет токена (UI-01).
  // Проверяются источники интерфейса, а не артефакт сборки: старый index.html
  // с эмодзи иначе блокирует собственную пересборку — гейт запирает сам себя.
  // Готовый артефакт проверяется отдельным тестом после build.
  const emojiHits = scanEmoji(['catalog/catalog.css']);

  // Иконки: каждая <svg class="icon"> обязана происходить из набора lucide.
  if (fs.existsSync(path.join(DIRS.catalog, 'index.html'))) {
    const html = fs.readFileSync(path.join(DIRS.catalog, 'index.html'), 'utf8');
    const inlineSvgs = (html.match(/<svg[^>]*>/g) || []).filter((t) => !/class="icon"/.test(t));
    // Разрешён один SVG без класса icon — это карта графа (данные, не пиктограмма).
    const allowed = inlineSvgs.filter((t) => !/viewBox="0 0 980/.test(t));
    if (allowed.length) {
      warnings.push(`каталог: ${allowed.length} SVG без класса icon — пользовательская графика вместо lucide (ICON-01)`);
    }
    const iconCount = (html.match(/class="icon"/g) || []).length;
    if (iconCount > 0) info.push(`иконки: ${iconCount} в каталоге, набор lucide (ICON-01)`);
  }

  if (emojiHits.length) {
    for (const h of emojiHits.slice(0, 5)) {
      errors.push(`эмодзи в ${h.file}:${h.line} — запрещены (ICON-01), используйте lucide (${h.char})`);
    }
  }

  const graph = buildGraph(labs, patterns, adopters, providers);
  return { errors, warnings, info, graph, labs, patterns };
}

/** Находит эмодзи и пиктографические символы в файлах. Возвращает координаты. */
export function scanEmoji(files) {
  const RE = /[\u{1F300}-\u{1FAFF}\u{2600}-\u{27BF}\u{2B00}-\u{2BFF}\u{FE0F}\u{2190}-\u{21FF}\u{2700}-\u{27BF}]/u;
  const hits = [];
  for (const rel of files) {
    const full = path.join(ROOT, rel);
    if (!fs.existsSync(full)) continue;
    const lines = fs.readFileSync(full, 'utf8').split('\n');
    lines.forEach((text, i) => {
      const m = text.match(RE);
      if (m) hits.push({ file: rel, line: i + 1, char: m[0] });
    });
  }
  return hits;
}

function buildGraph(labs, patterns, adopters, providers) {
  return {
    generatedAt: new Date().toISOString(),
    labs: labs
      .filter((l) => l.doc?.metadata)
      .map((l) => ({
        id: l.doc.metadata.id,
        name: l.doc.metadata.name,
        mission: l.doc.metadata.mission,
        domain: l.doc.metadata.domain,
        stage: l.doc.metadata.stage,
        reviewBy: l.doc.metadata.review_by,
        repo: l.doc.metadata.links?.repo,
        tags: l.doc.metadata.tags || [],
        usesPatterns: l.doc.spec?.uses?.patterns || [],
        usesPackages: l.doc.spec?.uses?.packages || [],
        providesPatterns: l.doc.spec?.provides?.patterns || [],
        providesPackages: l.doc.spec?.provides?.packages || [],
        publishes: l.doc.spec?.interfaces?.events?.publishes || [],
        subscribes: l.doc.spec?.interfaces?.events?.subscribes || [],
        agentReady: !!l.doc.spec?.ai?.agent_ready,
        active: l.doc.metadata.active !== false,
        activeReason: l.doc.metadata.active_reason || null,
      })),
    patterns: patterns
      .filter((p) => p.data?.id)
      .map((p) => ({
        id: p.data.id,
        title: p.data.title,
        status: p.data.status,
        maturity: p.data.maturity,
        owner: p.data.owner,
        reviewBy: p.data.review_by,
        package: p.data.package,
        tags: p.data.tags || [],
        adopters: adopters.get(p.data.id) || [],
        providers: providers.get(p.data.id) || [],
      })),
    edges: [
      ...labs.flatMap((l) =>
        (l.doc?.spec?.uses?.patterns || []).map((p) => ({ from: l.doc.metadata.id, to: p, kind: 'uses-pattern' }))
      ),
      ...labs.flatMap((l) =>
        (l.doc?.spec?.uses?.packages || []).map((p) => ({ from: l.doc.metadata.id, to: p, kind: 'uses-package' }))
      ),
      ...labs.flatMap((l) =>
        (l.doc?.spec?.interfaces?.events?.publishes || []).map((e) => ({ from: l.doc.metadata.id, to: e, kind: 'publishes' }))
      ),
    ],
  };
}

function printList(label, items, color) {
  if (!items.length) return;
  console.log(`\n${C.bold(label)} ${C.dim(`(${items.length})`)}`);
  for (const i of items) console.log(`  ${color ? color('•') : '•'} ${i}`);
}

// ---------------- команды ----------------

function cmdValidate() {
  const { errors, warnings, info } = validate();
  printList('Ошибки', errors, C.red);
  printList('Предупреждения', warnings, C.yellow);
  printList('Сведения', info, C.dim);
  console.log(
    `\n${errors.length ? C.red('✗ не прошло') : C.green('✓ прошло')} · ошибок: ${errors.length}, предупреждений: ${warnings.length}`
  );
  process.exitCode = errors.length ? 1 : 0;
}

function cmdDoctor() {
  const { errors, warnings, labs, patterns } = validate();
  console.log(C.bold('LABS Hub — doctor'));
  console.log(C.dim('Вопрос                                          Ответ'));
  const q = (label, value) => console.log(`${label.padEnd(48)} ${value}`);
  q('Лабораторий в реестре', labs.length);
  q('Паттернов в реестре', patterns.length);
  q('Лабораторий со ссылкой на паттерн', labs.filter((l) => l.doc?.spec?.uses?.patterns?.length).length);
  q('Лабораторий, готовых к агентам', labs.filter((l) => l.doc?.spec?.ai?.agent_ready).length);
  q('Блокирующих ошибок', errors.length ? C.red(errors.length) : C.green(0));
  q('Предупреждений', warnings.length ? C.yellow(warnings.length) : C.green(0));
  const oldest = labs
    .filter((l) => l.doc?.metadata?.review_by)
    .sort((a, b) => a.doc.metadata.review_by.localeCompare(b.doc.metadata.review_by))[0];
  if (oldest) q('Ближайшее ревью', `${oldest.doc.metadata.id} — ${oldest.doc.metadata.review_by}`);
  console.log('\nПервые предупреждения:');
  for (const w of warnings.slice(0, 8)) console.log(`  ${TAG.warning} ${w}`);
  if (errors.length) {
    console.log('\nОшибки нужно исправить:');
    for (const e of errors) console.log(`  ${TAG.error} ${e}`);
    process.exitCode = 1;
  }
}

/**
 * `for-agents` — машиночитаемый ответ на вопрос «что можно взять».
 *
 * Единственный адрес, который дают агенту. Формат стабилен: агент читает
 * его один раз и строит план, не заглядывая в HTML и не угадывая структуру.
 *
 * Достоверность честная: `verified: true` только там, где хаб проверил
 * наличие в репозитории по API. `verified: false` — это заявка реестра,
 * которую агент обязан подтвердить сам, прежде чем брать.
 */
export function buildForAgents(graph, { verified = null } = {}) {
  const { labs, patterns, edges } = graph;
  const active = labs.filter((l) => l.active !== false);

  // Проверка заявок по репозиториям: что реально лежит, а что только заявлено.
  // Без сети (или при ошибке) честно помечаем verified=false.
  const check = verified || verifyProvides(active, { root: ROOT });
  const byLab = new Map(check.map((c) => [c.lab, new Map(c.packages.map((p) => [p.name, p]))]));

  // Хаб — тоже поставщик: пакет может жить в packages/ хаба, пока его
  // не забрала ни одна лаборатория. Без этого заявка остаётся текстом.
  const hubPkgs = localPackages(ROOT);

  const take = patterns.map((p) => {
    const declared = (p.providers || []).slice();
    // Если провайдер — сам хаб, его нет среди лабораторий: добавляем отдельно.
    const providers = declared.map((id) => {
      const lab = labs.find((l) => l.id === id) || {};
      const isHub = id === 'hub';
      if (isHub) {
        const own = hubPkgs.find((h) => h.name === p.package);
        return {
          lab: 'hub',
          repo: null,
          package: p.package || null,
          verified: Boolean(own),
          path: own ? own.dir : null,
          note: own ? `пакет хаба ${own.dir}${own.version ? ' · v' + own.version : ''}` : 'в хабе нет такого пакета'
        };
      }
      // Пакет паттерна может быть не заявлен в provides.providers.
      // Ищем его у провайдера отдельно, иначе «verified=false» врёт о причине.
      let pkg = p.package ? byLab.get(id)?.get(p.package) : null;
      if (!pkg && p.package && lab.repo) {
        pkg = verifyProvides([{ id, repo: lab.repo, providesPackages: [p.package] }], { root: ROOT })?.[0]?.packages?.[0] || null;
      }
      return {
        lab: id,
        repo: lab.repo || null,
        package: p.package || null,
        // verified=true только если пакет найден в репозитории.
        verified: Boolean(pkg?.verified),
        path: pkg?.path || null,
        note: pkg ? pkg.reason : 'паттерн без пакета: копируется из описания'
      };
    });

    // Пакет есть в хабе, но провайдер не заявлен — это тоже повод взять.
    if (!providers.length && p.package) {
      const own = hubPkgs.find((h) => h.name === p.package);
      if (own) {
        providers.push({
          lab: 'hub',
          repo: null,
          package: p.package,
          verified: true,
          path: own.dir,
          note: `пакет хаба ${own.dir}${own.version ? ' · v' + own.version : ''}`
        });
      }
    }
    return {
      id: p.id,
      title: p.title,
      status: p.status,
      maturity: p.maturity,
      tags: p.tags || [],
      package: p.package || null,
      has_code: providers.some((x) => x.verified),
      take_from: providers,
      adopted_by: p.adopters || [],
      proof: (p.adopters || []).length >= 2 ? 'применим в нескольких проектах' : 'один проект'
    };
  });

  const offers = active.map((l) => ({
    lab: l.id,
    name: l.name,
    repo: l.repo,
    domain: l.domain,
    stage: l.stage,
    // Манифест — факт из репозитория, а не заявка. Имя шаблона в name
    // означает, что проект не переименован: как labs-* он не опубликуется.
    manifest: check.find((c) => c.lab === l.id)?.manifest || null,
    patterns: (l.providesPatterns || []).map((pid) => ({
      id: pid,
      description: patterns.find((p) => p.id === pid)?.title || null
    })),
    packages: (l.providesPackages || []).map((name) => {
      const p = byLab.get(l.id)?.get(name);
      return { name, verified: Boolean(p?.verified), path: p?.path || null, note: p?.reason || 'не проверено' };
    }),
    borrows: l.usesPatterns || []
  }));

  const allPkgs = check.flatMap((c) => c.packages);
  const verifiedPkgs = allPkgs.filter((p) => p.verified).length;

  // Пакет — это предложение, а не строка в списке. Агент должен понять,
  // зачем он ему, ещё до того как откроет код. Поэтому описание едет вместе
  // с путём, и «неполное описание» — видимый факт, а не догадка читателя.
  //
  // Предложение без кода — тоже предложение, но другого рода: его нельзя
  // подключить, можно только воспроизвести. Три состояния, которые нельзя
  // смешивать, иначе агент возьмёт «заявлено» за «готово»:
  //   ready — код в хабе, проверен, подключается;
  //   spec  — заявлен и описан, кода нет;
  //   need  — просят лаборатории, владельца нет: это нехватка, а не пакет.
  const wanted = new Map();
  for (const l of active) {
    for (const name of l.usesPackages || []) {
      if (!wanted.has(name)) wanted.set(name, []);
      wanted.get(name).push(l.id);
    }
  }

  const mkPkg = (name, src) => {
    const pat = patterns.find((x) => x.id === src.pattern);
    const missing = ['problem', 'does', 'take_when'].filter((k) => !src.offer?.[k]);
    return {
      name,
      state: src.state,
      version: src.version || null,
      path: src.dir || null,
      // Откуда взято: вторая реализация — не пакет, а расхождение.
      origin: src.origin || null,
      pattern: src.pattern || null,
      title: pat?.title || null,
      deps: src.deps || [],
      // Ответы на вопросы того, кому предлагают взять чужое.
      problem: src.offer?.problem || null,
      does: src.offer?.does || null,
      take_when: src.offer?.take_when || null,
      dont_take_when: src.offer?.dont_take_when || null,
      // Спрос и предложение: кто просит, кто заявил. null — никто.
      need: src.need || [],
      provider: src.provider || null,
      // Описание проверяется: пустые поля видны, а не замалчиваются.
      described: missing.length === 0,
      missing
    };
  };

  const packages = [];

  // 1. Готовые: код живёт в хабе.
  for (const h of hubPkgs) {
    packages.push(mkPkg(h.name, { ...h, state: 'ready', need: wanted.get(h.name) || [] }));
  }

  // 2. Заявленные: паттерн называет пакет, лаборатория заявила его в provides.
  for (const pat of patterns.filter((x) => x.package)) {
    if (packages.some((x) => x.name === pat.package)) continue;
    const prov = (pat.providers || []).filter((x) => x !== 'hub');
    const need = wanted.get(pat.package) || [];
    const claimed = allPkgs.some((x) => x.name === pat.package);
    if (!prov.length && !claimed && !need.length) continue;
    // Описание берём из карточки паттерна: у заявки нет package.json,
    // в котором оно должно было бы жить. Это и есть разрыв, а не оформление.
    // Описание берём из карточки: другого источника у заявки нет. Проблему
    // и решение пишем словами паттерна, а не придумываем заново.
    // graph.patterns не хранит тело карточки — читаем его из файлов.
    const src = loadPatterns().find((x) => x.data.id === pat.id);
    const body = src?.body || '';
    const offer = {
      problem: section(body, 'Проблема'),
      does: section(body, 'Решение'),
      take_when: section(body, 'Когда не применять') ? null : null,
      dont_take_when: section(body, 'Когда не применять')
    };
    // «Когда брать» из карточки не читается машиной — берём название паттерна
    // как признак: этого достаточно, чтобы понять, тот ли это случай.
    offer.take_when = `если задача совпадает с приёмом «${pat.title}»`;
    packages.push(
      mkPkg(pat.package, { state: 'spec', pattern: pat.id, need, provider: prov[0] || null, offer })
    );
  }

  // 3. Нехватка: просят, но ни кода, ни паттерна, ни владельца.
  for (const [name, need] of wanted) {
    if (packages.some((x) => x.name === name)) continue;
    packages.push(mkPkg(name, { state: 'need', need }));
  }

  return {
    format: 'labs.for-agents/1',
    purposes: [
      'взять готовый паттерн, а не изобретать',
      'найти, кто уже решил задачу в этом домене',
      'увидеть, какие соглашения приняты и где они нарушены'
    ],
    how_to_use: [
      'шаг 1: посмотри packages — там у каждого пакета problem (что болит), does (что он делает) и take_when (когда брать)',
      'шаг 1б: найди паттерн по tags или title в разделе take',
      'шаг 2: возьми take_from[].repo и проверь, что ref существует в репозитории',
      'шаг 3: если verified=false — считай это заявкой, а не фактом',
      'шаг 4: чтобы предложить своё решение, добавь provides в registry/labs/<id>.yaml'
    ],
    stats: {
      labs: active.length,
      patterns: patterns.length,
      edges: edges.length,
      patterns_with_code: take.filter((p) => p.has_code).length,
      packages_claimed: allPkgs.length,
      packages_verified: verifiedPkgs,
      manifests_with_template_name: offers.filter(
        (o) => o.manifest?.name && !/^labs[-.]/.test(o.manifest.name)
      ).length,
      // Сколько предложений описано так, что их можно брать осознанно.
      packages_described: packages.filter((p) => p.described).length
    },
    // Честная оговорка: агент должен знать, что именно проверено.
    caveat:
      allPkgs.length === 0
        ? 'пакетов не заявлено'
        : verifiedPkgs === allPkgs.length
          ? `все ${allPkgs.length} пакетов найдены в репозиториях`
          : `пакетов ${allPkgs.length}, найдено в репозиториях ${verifiedPkgs}: остальное — заявки, проверяй перед использованием`,
    take,
    // Пакеты: что это, какую проблему решает и когда его брать.
    // Пусто только если пакетов нет — тогда и предлагать нечего.
    packages,
    offers,
    glossary: {
      pattern: 'приём с описанием и владельцем; можно скопировать или подключить пакетом',
      provides: 'лаборатория заявляет, что даёт это другим',
      uses: 'лаборатория заявляет, что берёт это у других',
      adopted_by: 'кто реально использует — доказательство применимости'
    }
  };
}

function renderCatalogFiles(graph) {
  return {
    'catalog/labs.json': JSON.stringify(graph, null, 2) + '\n',
    'catalog/for-agents.json': JSON.stringify(buildForAgents(graph), null, 2) + '\n',
    'catalog/index.html': renderCatalog(graph),
  };
}

function writeCatalogFiles(files) {
  for (const [rel, content] of Object.entries(files)) {
    const destination = path.join(ROOT, rel);
    fs.mkdirSync(path.dirname(destination), { recursive: true });
    fs.writeFileSync(destination, content);
  }
}

export function findCatalogDrift(files, root = ROOT) {
  return Object.entries(files)
    .filter(([rel, content]) => {
      const destination = path.join(root, rel);
      const current = fs.existsSync(destination) ? fs.readFileSync(destination, 'utf8') : '';
      return current !== content;
    })
    .map(([rel]) => rel);
}

function cmdBuild({ check = false } = {}) {
  const { errors, graph } = validate();
  if (errors.length) {
    console.error(C.red('Сборка каталога остановлена: реестр невалиден.'));
    for (const e of errors) console.error(`  ${TAG.error} ${e}`);
    process.exitCode = 1;
    return;
  }

  // generatedAt меняется при сборке, поэтому проверка сохраняет текущее значение
  // метаданных и сравнивает только содержимое, полученное из актуального реестра.
  let outputGraph = graph;
  if (check) {
    try {
      const current = JSON.parse(fs.readFileSync(path.join(DIRS.catalog, 'labs.json'), 'utf8'));
      if (typeof current.generatedAt === 'string') {
        outputGraph = { ...graph, generatedAt: current.generatedAt };
      }
    } catch {
      // Отсутствующий или повреждённый файл ниже будет отмечен как drift.
    }
  }
  const files = renderCatalogFiles(outputGraph);

  if (check) {
    const drift = findCatalogDrift(files);
    for (const rel of drift) {
      console.error(C.red(`✗ ${rel} устарел — запусти \`npm run build\` и закоммить`));
    }
    if (drift.length) process.exitCode = 1;
    else console.log(C.green('✓ каталог соответствует реестру'));
    return;
  }

  writeCatalogFiles(files);
  console.log(C.green(`✓ каталог собран: ${graph.labs.length} лабораторий, ${graph.patterns.length} паттернов, ${graph.edges.length} связей`));
  console.log(C.dim('  catalog/labs.json · catalog/index.html'));
}

function cmdNew(args) {
  const [kind, id] = args;
  if (!kind || !id) {
    console.error('Использование: npm run new -- lab <id>  |  npm run new -- pattern <P-0000> <title>');
    process.exitCode = 1;
    return;
  }
  if (kind === 'lab') {
    const dest = path.join(DIRS.labs, `${id}.yaml`);
    if (fs.existsSync(dest)) {
      console.error(`уже существует: ${path.relative(ROOT, dest)}`);
      process.exitCode = 1;
      return;
    }
    const tpl = `apiVersion: labs/v1
kind: Lab
metadata:
  id: ${id}
  name: ${id}.lab
  mission: Одно предложение о проблеме и пользователе.
  domain: devtools
  stage: idea
  created: ${TODAY}
  review_by: ${new Date(Date.now() + 90 * 86400000).toISOString().slice(0, 10)}
  owners: [Ulyanique]
  links:
    repo: https://github.com/Ulyanique/CHANGE-ME
spec:
  stack: { language: TypeScript }
  uses:
    patterns: []
    packages: []
  provides: {}
  data:
    classification: public
    pii: false
  ai:
    agent_ready: false
`;
    fs.writeFileSync(dest, tpl);
    console.log(C.green(`✓ создан ${path.relative(ROOT, dest)} — заполни mission и repo`));
    return;
  }
  if (kind === 'pattern') {
    const title = args.slice(2).join(' ') || 'Без названия';
    const dest = path.join(DIRS.patterns, `P-${id.replace(/^P-/, '')}.md`);
    fs.writeFileSync(
      dest,
      `---
id: ${id.startsWith('P-') ? id : 'P-' + id}
title: ${title}
status: proposed
maturity: experiment
owner: Ulyanique
since: ${TODAY}
review_by: ${new Date(Date.now() + 90 * 86400000).toISOString().slice(0, 10)}
package: null
tags: []
---

## Проблема

## Решение

## Как принять
`
    );
    console.log(C.green(`✓ создан ${path.relative(ROOT, dest)}`));
    return;
  }
  console.error(`неизвестный тип: ${kind}`);
  process.exitCode = 1;
}

const SVG_STAGE_COLORS = {
  idea: '#6b7280', spike: '#8b5cf6', mvp: '#3b82f6', beta: '#f59e0b', stable: '#10b981', sunset: '#ef4444',
};

function esc(s = '') {
  return String(s).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
}

// --- иконки: только lucide, только локально (ICON-01) ----------------------
// Набор лежит в catalog/icons/. Эмодзи запрещены: они не наследуют цвет
// токена и рисуются по-разному в разных ОС.
const ICON_CACHE = new Map();

function iconRaw(name) {
  if (ICON_CACHE.has(name)) return ICON_CACHE.get(name);
  const file = path.join(DIRS.catalog, 'icons', `${name}.svg`);
  let body = null;
  if (fs.existsSync(file)) {
    const raw = fs.readFileSync(file, 'utf8');
    const m = raw.match(/<svg[^>]*>([\s\S]*)<\/svg>/);
    if (m) body = m[1].replace(/\s+/g, ' ').trim();
  }
  ICON_CACHE.set(name, body);
  return body;
}

/**
 * Инлайн-SVG иконки lucide. color: currentColor, stroke-width 2 — из набора,
 * без правок. Декоративная иконка получает aria-hidden; если передан label,
 * иконка становится осмысленной картинкой.
 */
function icon(name, { size = 16, label = '' } = {}) {
  const body = iconRaw(name);
  if (!body) {
    // Молча рисовать пустоту нельзя: отсутствие иконки — это дефект сборки.
    throw new Error(`иконка lucide не найдена: ${name} (ожидалась catalog/icons/${name}.svg)`);
  }
  const a11y = label ? `role="img" aria-label="${esc(label)}"` : 'aria-hidden="true"';
  return `<svg class="icon" width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" ${a11y}>${body}</svg>`;
}

/** Иконка статуса: успех / предупреждение / ошибка / информация. */
function iconStatus(kind, label = '') {
  const map = { ok: 'check', warn: 'triangle-alert', bad: 'circle-alert', info: 'info', none: 'x' };
  return icon(map[kind] || 'info', { label });
}

export function renderCatalog(graph, options = {}) {
  /*
   * Каталог строится строго по standards/ui-ux.md:
   * шапка ≥ header, панель каталога (panel-start), рабочая область с картой,
   * инспектор (panel-end), строка статуса. Ни одной геометрии вне токенов.
   * Стили — catalog/catalog.css (токены --lab-*), значений в разметке нет.
   */
  const stages = ['idea', 'spike', 'mvp', 'beta', 'stable', 'sunset'];
  // Активный состав — впереди, отложенные — ниже и с пометкой: каталог должен
  // показывать, за чем хаб отвечает, а не свалку из шести карточек.
  const labList = [...graph.labs].sort(
    (a, b) =>
      Number(a.active === false) - Number(b.active === false) ||
      stages.indexOf(a.stage) - stages.indexOf(b.stage) ||
      a.id.localeCompare(b.id)
  );
  const patList = [...graph.patterns].sort((a, b) => a.id.localeCompare(b.id));

  const today = new Date().toISOString().slice(0, 10);
  const staleLabs = labList.filter((l) => !l.reviewBy || l.reviewBy < today);
  const adopters = (pid) => graph.edges.filter((e) => e.kind === 'uses-pattern' && e.to === pid).map((e) => e.from);
  const orphanPatterns = patList.filter((p) => p.status === 'adopted' && adopters(p.id).length === 0);
  const statelessPatterns = patList.filter((p) => p.providers.length === 0);

  // --- карта: колонки по стадиям, строки справа ---
  const W = 980;
  const colW = 156;
  const rowH = 30;
  const x0 = 8;
  const patX = x0 + stages.length * colW + 32;
  const patY = new Map(patList.map((p, i) => [p.id, 44 + i * (rowH + 6)]));
  const labPos = new Map();
  stages.forEach((s, col) => {
    labList.filter((l) => l.stage === s).forEach((l, row) => {
      labPos.set(l.id, { x: x0 + col * colW, y: 44 + row * rowH });
    });
  });

  const edgesSvg = [];
  for (const l of labList) {
    const from = labPos.get(l.id);
    if (!from) continue;
    for (const pid of l.usesPatterns) {
      const to = patY.get(pid);
      if (to === undefined) continue;
      const x1 = from.x + 120;
      const y1 = from.y + 9;
      const x2 = patX - 6;
      const y2 = to + 9;
      const mx = (x1 + x2) / 2;
      edgesSvg.push(
        `<path d="M${x1},${y1} C${mx},${y1} ${mx},${y2} ${x2},${y2}" fill="none" stroke="currentColor" stroke-opacity="0.22" stroke-width="1"/>`
      );
    }
  }

  // Обрезка по видимой ширине: узкая рамка не должна рвать текст наружу.
  const clip = (text, max) => (text.length > max ? text.slice(0, max - 1) + '…' : text);

  const labSvg = labList
    .map((l) => {
      const p = labPos.get(l.id);
      if (!p) return '';
      const stale = !l.reviewBy || l.reviewBy < today;
      return `<g>
  <rect x="${p.x}" y="${p.y}" width="120" height="18" fill="none" stroke="currentColor" stroke-opacity="0.35"/>
  <text x="${p.x + 5}" y="${p.y + 12}" font-family="var(--lab-font-mono)" font-size="9.5" fill="currentColor">${esc(clip(l.id, 16))}</text>
  <circle cx="${p.x + 112}" cy="${p.y + 9}" r="2" fill="${stale ? 'var(--lab-color-warn)' : 'var(--lab-color-ok)'}"/>
</g>`;
    })
    .join('\n');

  const patSvg = patList
    .map((p) => {
      const y = patY.get(p.id);
      const n = adopters(p.id).length;
      const mark = p.status === 'adopted' ? (n ? 'var(--lab-color-ok)' : 'var(--lab-color-danger)') : 'var(--lab-color-ink-faint)';
      return `<g>
  <rect x="${patX}" y="${y}" width="300" height="18" fill="none" stroke="currentColor" stroke-opacity="0.22"/>
  <rect x="${patX}" y="${y}" width="2" height="18" fill="${mark}"/>
  <text x="${patX + 8}" y="${y + 12}" font-family="var(--lab-font-mono)" font-size="9.5" fill="currentColor">${esc(p.id)}</text>
  <text x="${patX + 62}" y="${y + 12}" font-family="var(--lab-font-sans)" font-size="9.5" fill="currentColor" opacity="0.75">${esc(p.title.length > 28 ? p.title.slice(0, 27) + '…' : p.title)}</text>
  <text x="${patX + 262}" y="${y + 12}" font-family="var(--lab-font-mono)" font-size="9.5" fill="${n ? 'currentColor' : 'var(--lab-color-danger)'}" text-anchor="end">${n ? '×' + n : '0'}</text>
</g>`;
    })
    .join('\n');

  // Заголовок колонки: имя обрезается по ширине колонки, счётчик — сбоку.
  // Длинное имя стадии раньше наезжало на соседнюю колонку.
  const headLabel = (s) => {
    const max = Math.floor((colW - 24) / 6.2); // ~6.2px на символ при 9px mono
    return s.toUpperCase().length > max ? s.toUpperCase().slice(0, max - 1) + '…' : s.toUpperCase();
  };
  const stageHeads = stages
    .map((s, i) => {
      const x = x0 + i * colW;
      const n = labList.filter((l) => l.stage === s).length;
      return `<text x="${x}" y="26" font-family="var(--lab-font-mono)" font-size="9" letter-spacing="0.08em" fill="currentColor" opacity="0.55">${esc(headLabel(s))}</text>
  <text x="${x + 120}" y="26" font-family="var(--lab-font-mono)" font-size="9" fill="currentColor" opacity="0.35" text-anchor="end">${n}</text>
  <line x1="${x}" y1="32" x2="${x + 120}" y2="32" stroke="currentColor" stroke-opacity="0.18"/>`;
    })
    .join('\n');

  const mapH = 44 + Math.max(labList.length, patList.length) * (rowH + 6) + 8;

  // --- каталог (слева) ---
  const groups = stages
    .map((s) => {
      const items = labList.filter((l) => l.stage === s);
      if (!items.length) return '';
      return `<div class="group">
  <div class="group-title"><span class="label">${s}</span><span class="count">${items.length}</span></div>
  ${items
    .map(
      (l) => `<button class="row" data-lab="${esc(l.id)}" aria-current="${options.selected === l.id ? 'true' : 'false'}" aria-haspopup="menu">
    <span class="row-main">
      <span class="id">${esc(l.id)}</span>
      <span class="n${l.usesPatterns.length ? '' : ' bad'}">${l.usesPatterns.length || '—'}</span>
    </span>
    ${l.active === false ? `<span class="row-sub"><span class="chip warn">${iconStatus('warn')}вне состава</span></span>` : ''}
  </button>`
    )
    .join('\n')}
</div>`;
    })
    .join('\n');

  // --- таблицы ---
  const labRows = labList
    .map(
      (l) => `<tr tabindex="0" data-lab="${esc(l.id)}" aria-selected="${options.selected === l.id ? 'true' : 'false'}">
  <td><code>${esc(l.id)}</code></td>
  <td>${esc(l.name)}${l.active === false ? ` <span class="chip warn">${iconStatus('warn', 'вне состава')}вне состава</span>` : ''}</td>
  <td>${esc(l.domain)}</td>
  <td>${esc(l.stage)}</td>
  <td>${l.usesPatterns.map((x) => `<code>${esc(x)}</code>`).join(' ') || '<span class="hint">—</span>'}</td>
  <td>${l.agentReady ? 'да' : '<span class="hint">нет</span>'}</td>
  <td>${!l.reviewBy ? '<span class="bad-text">нет</span>' : l.reviewBy < today ? `<span class="warn-text">${esc(l.reviewBy)}</span>` : esc(l.reviewBy)}</td>
</tr>`
    )
    .join('\n');

  // --- пакеты как предложения ---
  // Не список имён, а ответ: что болит, что пакет делает и когда его брать.
  // Три состояния видны сразу: готовое, заявленное и нехватку. Нехватка —
  // самое полезное, что хаб может показать: «это нужно всем, а его нет».
  const pkgOffers = buildForAgents(graph).packages;
  const stateChip = (st) =>
    st === 'ready'
      ? `<span class="chip ok">${iconStatus('ok', 'готов')}готов</span>`
      : st === 'spec'
        ? `<span class="chip warn">${iconStatus('warn', 'заявлен, кода нет')}заявлен</span>`
        : `<span class="chip bad">${iconStatus('bad', 'нужен, владельца нет')}нужен</span>`;

  const pkgCards = pkgOffers
    .map((o) => {
      const meta = [
        o.version ? `<code>v${esc(o.version)}</code>` : '',
        o.pattern ? `<code>${esc(o.pattern)}</code>` : '',
        o.deps.length ? `<span class="warn-text">зависимостей: ${o.deps.length}</span>` : '<span class="hint">0 зависимостей</span>'
      ].filter(Boolean).join('<span class="sep">·</span>');

      // У нехватки нет описания — и это не «неполное описание», а другой факт:
      // неизвестно даже, что это должно быть. Врать описанием нельзя.
      const fields =
        o.state === 'need'
          ? `<dl class="pkg-fields">
    <div class="pkg-field"><dt>просят</dt><dd>${o.need.map((x) => `<code>${esc(x)}</code>`).join(' ')} — но владельца нет</dd></div>
    <div class="pkg-field"><dt>что делать</dt><dd>${o.pattern ? 'описание в карточке паттерна' : 'сначала решить, что это и чей это пакет'}</dd></div>
  </dl>`
          : `<dl class="pkg-fields">
    <div class="pkg-field"><dt>проблема</dt><dd>${o.problem ? esc(o.problem) : '<span class="bad-text">не описана — непонятно, зачем он</span>'}</dd></div>
    <div class="pkg-field"><dt>что делает</dt><dd>${o.does ? esc(o.does) : '<span class="bad-text">не описано</span>'}</dd></div>
    <div class="pkg-field"><dt>когда брать</dt><dd>${o.take_when ? esc(o.take_when) : '<span class="bad-text">не описано</span>'}</dd></div>
    ${o.dont_take_when ? `<div class="pkg-field"><dt>когда не брать</dt><dd>${esc(o.dont_take_when)}</dd></div>` : ''}
  </dl>`;

      return `<article class="pkg pkg-${esc(o.state)}" aria-labelledby="pkg-${esc(o.name)}">
  <header class="pkg-head">
    <code class="pkg-name" id="pkg-${esc(o.name)}">${esc(o.name)}</code>
    ${stateChip(o.state)}
    <span class="spacer"></span>
    ${o.need.length ? `<span class="hint">просят: ${o.need.length}</span>` : ''}
  </header>
  ${fields}
  <footer class="pkg-foot">
    <span class="hint">${o.path ? esc(o.path) : 'кода нет'}${o.origin ? ` · взят из ${esc(o.origin)}` : ''}</span>
    <span class="spacer"></span>
    ${meta}
  </footer>
</article>`;
    })
    .join('\n');

  const readyN = pkgOffers.filter((o) => o.state === 'ready').length;
  const needN = pkgOffers.filter((o) => o.state === 'need').length;
  const pkgSection = pkgOffers.length
    ? `<section class="section" id="packages">
      <div class="section-head"><span class="label">${icon('package')}пакеты — предложения</span><span class="spacer"></span><span class="count">готово ${readyN} · заявлено ${pkgOffers.length - readyN - needN} · не хватает ${needN}</span></div>
      <div class="body pkg-list">${pkgCards}</div>
    </section>`
    : '';

  const patRows = patList
    .map((p) => {
      const n = adopters(p.id).length;
      const statusCls = p.status === 'adopted' && !n ? 'bad' : p.status === 'adopted' ? 'ok' : '';
      return `<tr data-pattern="${esc(p.id)}" id="pattern-${esc(p.id)}">
  <td><code>${esc(p.id)}</code></td>
  <td>${esc(p.title)}</td>
  <td><span class="chip ${statusCls}">${statusCls === 'ok' ? iconStatus('ok', 'принят') : statusCls === 'bad' ? iconStatus('bad', 'принят, но не используется') : iconStatus('info', 'предложен')}${esc(p.status)}</span></td>
  <td>${esc(p.maturity)}</td>
  <td>${n ? `<code>${n}</code>` : '<span class="bad-text">0</span>'}</td>
</tr>`;
    })
    .join('\n');

  const selected = labList.find((l) => l.id === options.selected) || labList[0];
  const inspector = selected
    ? `<div class="field"><span class="label">лаборатория</span><p class="title">${esc(selected.name)}</p></div>
<div class="field"><span class="label">миссия</span><span class="v wrap">${esc(selected.mission)}</span></div>
<div class="field"><span class="label">стадия</span><span class="v">${esc(selected.stage)}${selected.active === false ? ` <span class="chip warn">${iconStatus('warn')}вне состава</span>` : ''}</span></div>
${selected.active === false && selected.activeReason ? `<div class="field"><span class="label">почему отложена</span><span class="v wrap">${esc(selected.activeReason)}</span></div>` : ''}
<div class="field"><span class="label">домен</span><span class="v">${esc(selected.domain)}</span></div>
<div class="field"><span class="label">использует паттерны</span><div class="chips">${selected.usesPatterns.map((x) => `<span class="chip">${esc(x)}</span>`).join('') || '<span class="hint">нет</span>'}</div></div>
<div class="field"><span class="label">предоставляет</span><div class="chips">${[...selected.providesPatterns, ...selected.providesPackages].map((x) => `<span class="chip">${esc(x)}</span>`).join('') || '<span class="hint">нет</span>'}</div></div>
<div class="field"><span class="label">события</span><div class="chips">${selected.publishes.map((x) => `<span class="chip ok">${esc(x)}</span>`).join('') || '<span class="hint">не публикует</span>'}</div></div>
<div class="field"><span class="label">агент</span><span class="v">${selected.agentReady ? 'готов' : 'нет'}</span></div>
<div class="field"><span class="label">ревью</span><span class="v ${!selected.reviewBy || selected.reviewBy < today ? 'warn-text' : ''}">${esc(selected.reviewBy || 'не назначено')}</span></div>
<div class="field"><span class="label">репозиторий</span><span class="v wrap"><a class="plain" href="${esc(selected.repo || '#')}">${esc((selected.repo || '').replace('https://github.com/', ''))}</a></span></div>`
    : '<span class="hint">Нет данных</span>';

  // --- панель оркестратора: читаем последний план, если он есть ---
  let orchestratorPanel = '';
  const planPath = path.join(DIRS.catalog, 'plan.json');
  if (fs.existsSync(planPath)) {
    try {
      const plan = readJson(planPath);
      const h = plan.health;
      const bars = [
        ['доступность', h.reachable, h.labs],
        ['стандарт', h.withStandardsMirror, h.labs],
        ['тесты', h.withTests, h.labs],
        ['CI', h.withCi, h.labs],
      ];
      // Переиспользование — отдельная строка: 0/12 означает, что общие пакеты
      // существуют как заявка, а не как зависимости. Это честнее, чем «15 общих».
      if (h.reuse) bars.push(['переиспользование пакетов', h.reuse.packagesInstalled, h.reuse.packagesClaimed]);
      const barRows = bars
        .map(([name, n, total]) => {
          const pct = total ? Math.round((n / total) * 100) : 0;
          const cls = n === total ? 'ok' : n === 0 ? 'bad' : 'warn';
          // Ширина — дискретным классом, без inline-стилей (UI-01).
          const bucket = [0, 17, 33, 50, 67, 83, 100].reduce((best, v) =>
            Math.abs(v - pct) < Math.abs(best - pct) ? v : best, 0);
          return `<tr><td>${esc(name)}</td><td><span class="meter m-${bucket}"><i class="${cls}"></i></span></td><td class="num">${n}/${total}</td></tr>`;
        })
        .join('');
      // План — не таблица. Пять колонок в панели 330px рвали слова
      // («лаборатори|и») и выдавливали «охват» за край. Карточка
      // переносится, а не ломается: при любой ширине она читается.
      const actionRows = (plan.actions || [])
        .map(
          (a) => `<li class="action">
  <details>
    <summary class="action-sum">
      <span class="chip ${a.priority === 'P0' ? 'bad' : a.priority === 'P1' ? 'warn' : ''}">${a.priority === 'P0' ? iconStatus('bad') : a.priority === 'P1' ? iconStatus('warn') : iconStatus('info')}${esc(a.priority)}</span>
      <span class="action-title">${esc(a.title)}</span>
      <span class="action-scope">${esc(a.target)}</span>
    </summary>
    <div class="action-body">
      <p class="action-why">${esc(a.why)}</p>
      <div class="action-meta">
        <code class="action-id">${esc(a.id)}</code>
        ${a.ownerAction ? '<span class="chip">решение владельца</span>' : ''}
        ${a.effort ? `<span class="effort">${esc(a.effort)}</span>` : ''}
      </div>
    </div>
  </details>
</li>`
        )
        .join('');
      // --- целостность копии стандарта: сверка с фактическим Drive по MD5 ---
      let integrityBlock = '';
      const integrityPath = path.join(DIRS.catalog, 'standards-integrity.json');
      if (fs.existsSync(integrityPath)) {
        try {
          const integ = readJson(integrityPath);
          const stale = new Set(integ.staleManifestFiles || []);
          const drift = integ.rows
            .filter((r) => stale.has(r.file))
            .map(
              (r) => `<tr>
  <td><code>${esc(r.file)}</code></td>
  <td><code class="hint">${esc(String(r.manifestSha).slice(0, 8))}</code></td>
  <td><code class="hint">${esc(r.localSha.slice(0, 8))}</code></td>
  <td><span class="chip ok">${iconStatus('ok', 'верно')}верно</span></td>
</tr>`
            )
            .join('');
          integrityBlock = `<div class="section-head"><span class="label">${icon('shield-check')}целостность стандарта</span><span class="spacer"></span><span class="count">${esc(integ.byteIdenticalToDrive)}/${esc(integ.total)} сверено с Drive</span></div>
    <div class="body">
      ${
        drift
          ? `<p class="hint">Все ${esc(integ.total)} файлов стандарта совпадают с Drive по MD5. Но манифест v${esc(integ.manifestVersion)} описывает <b>другие</b> байты для ${esc(integ.staleManifestFiles.length)} файлов — их правили, не пересчитав хэши. Копия верна, устарел манифест.</p>
      <table class="spaced">
        <thead><tr><th>файл</th><th>sha в манифесте</th><th>sha фактически</th><th>drive</th></tr></thead>
        <tbody>${drift}</tbody>
      </table>`
          : `<p class="hint">Все файлы стандарта совпадают и с Drive, и с манифестом.</p>`
      }
    </div>`;
        } catch {
          integrityBlock = '';
        }
      }

      // --- полнота реестра: идеи, а не репозитории ---
      let orgBlock = '';
      const orgPath = path.join(DIRS.catalog, 'org.json');
      if (fs.existsSync(orgPath)) {
        try {
          const org = readJson(orgPath);
          const known = org.own.length - org.unregistered.length;
          const pct = org.own.length ? Math.round((known / org.own.length) * 100) : 0;
          const bucket = [0, 17, 33, 50, 67, 83, 100].reduce((best, v) =>
            Math.abs(v - pct) < Math.abs(best - pct) ? v : best, 0);
          // В реестре шесть идей; версии proto-N — история, не пробел.
          const hist = (org.history || [])
            .map((h) => `<tr><td>${esc(h.name)}</td><td class="num">${h.versions.length}</td><td><span class="hint">${esc(h.versions.map((r) => r.replace(/^.*\.proto-/, 'v')).join(' → '))}</span></td></tr>`)
            .join('');
          const pend = (org.pending || [])
            .map((p2) => `<tr><td>${esc(p2.name)}</td><td class="num">${p2.kind === 'idea' ? p2.versions.length : '—'}</td><td><span class="chip warn">${iconStatus('warn')}решение владельца</span></td></tr>`)
            .join('');
          orgBlock = `<div class="section-head"><span class="label">${icon('package')}полнота реестра</span><span class="spacer"></span><span class="count">${known}/${org.own.length} собственных репозиториев</span></div>
    <div class="body">
      <table class="meters"><tbody>
        <tr><td>идеи в реестре</td><td><span class="meter m-${bucket}"><i class="${known === org.own.length ? 'ok' : 'warn'}"></i></span></td><td class="num">${known}/${org.own.length}</td></tr>
      </tbody></table>
      <p class="hint">В организации ${esc(org.total)} репозиториев: собственных ${esc(org.own.length)}, форков ${esc(org.forks.length)}. Форки — референсы из REPOSITORIES-USED, в аудит не входят. <code>proto-N</code> — версии одной идеи, а не отдельные лаборатории.</p>
      ${
        hist
          ? `<div class="section-head"><span class="spacer"></span><span class="count">история · ${(org.history || []).length} идей</span></div>
      <table class="spaced">
        <thead><tr><th>идея</th><th>версий</th><th>версии</th></tr></thead>
        <tbody>${hist}</tbody>
      </table>`
          : ''
      }
      ${
        pend
          ? `<div class="section-head"><span class="spacer"></span><span class="count">требуют решения · ${(org.pending || []).length}</span></div>
      <table class="spaced">
        <thead><tr><th>идея</th><th>версий</th><th>статус</th></tr></thead>
        <tbody>${pend}</tbody>
      </table>`
          : ''
      }
    </div>`;
        } catch {
          orgBlock = '';
        }
      }

      orchestratorPanel = `<section class="section" id="orchestrator">
  <div class="section-head"><span class="label">${icon('network')}оркестратор</span><span class="spacer"></span><span class="count">план от ${esc((plan.generatedAt || '').slice(0, 16).replace('T', ' '))}</span></div>
  <div class="body">
    <table class="meters"><tbody>${barRows}</tbody></table>
    <ol class="plan">${actionRows}</ol>
  </div>
  ${integrityBlock}
  ${orgBlock}
</section>`;
    } catch {
      orchestratorPanel = '';
    }
  }


  // --- сводка: ответ на «что это и зачем» до всяких цифр ---
  // Считаем не «сколько действий», а «что это даёт»: какие расхождения
  // найдены по фактическому коду лабораторий, а не по анкетам.
  const activeLabs = labList.filter((l) => l.active !== false);
  // Считаем только то, что хаб реально измерил по коду. Никаких оценок.
  let topFindings = [];
  try {
    const plan = readJson(path.join(DIRS.catalog, 'plan.json'));
    const byCode = new Map();
    for (const a of plan.actions || []) {
      if (a.ownerAction) continue;
      const k = a.code || a.kind;
      if (!byCode.has(k)) byCode.set(k, { code: k, title: a.title, targets: new Set() });
      byCode.get(k).targets.add(a.target);
    }
    // target — это "4 лабораторий" или "fx": считаем охват из строки.
    const scope = (t) => {
      const m = /^(\d+)/.exec(String(t));
      return m ? Number(m[1]) : 1;
    };
    topFindings = [...byCode.values()]
      .map((f) => ({
        code: f.code,
        what: f.title,
        n: [...f.targets].reduce((acc, t) => acc + scope(t), 0)
      }))
      .sort((a, b) => b.n - a.n)
      .slice(0, 3);
  } catch {}

  const summaryPanel = `<section class="section hero">
  <div class="body">
    <h1 class="hero-title">Один реестр на все лаборатории</h1>
    <p class="hero-lead">
      Хаб ничего не требует и не управляет. Он <strong>читает</strong> код лабораторий
      и сверяет с тем, что они сами о себе заявили. Расхождение — находка, а не выговор.
    </p>
    <dl class="hero-facts">
      <div><dt>в составе</dt><dd>${activeLabs.length}</dd></div>
      <div><dt>паттернов</dt><dd>${patList.length}</dd></div>
      <div><dt>связей «берёт»</dt><dd>${graph.edges.length}</dd></div>
      <div><dt>находок</dt><dd>${topFindings.reduce((a, b) => a + b.n, 0)}</dd></div>
    </dl>
    <p class="hero-agent">
      <strong>Для агента:</strong>
      <a class="plain" href="/for-agents.json"><code>catalog/for-agents.json</code></a>
      — что можно взять, откуда и чему не верить.
      <a class="plain" href="/AGENTS.md">AGENTS.md</a> — то же словами.
    </p>
    ${
      topFindings.length
        ? `<ul class="hero-found">${topFindings
            .map((f) => `<li><span class="n">${f.n}</span> ${esc(f.what)}</li>`)
            .join('')}</ul>`
        : ''
    }
  </div>
</section>`;

  const problems = [];
  if (staleLabs.length) problems.push(`просрочено ревью: ${staleLabs.length}`);
  if (orphanPatterns.length) problems.push(`принятых без adopter-ов: ${orphanPatterns.length}`);
  if (statelessPatterns.length) problems.push(`без кода: ${statelessPatterns.length}`);

  return `<!doctype html>
<html lang="ru">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>LABS — каталог экосистемы</title>
<link rel="stylesheet" href="/tokens.css">
<link rel="stylesheet" href="/catalog.css">
<script>
  /* UI-02: тема применяется до первой отрисовки, чтобы не было вспышки. */
  (function () {
    try {
      var t = localStorage.getItem('lab.theme') || 'system';
      if (t === 'dark' || t === 'light') document.documentElement.setAttribute('data-theme', t);
    } catch (e) {}
  })();
</script>
</head>
<body>
<header class="header">
  <a class="brand" href="/">LABS</a>
  <span class="sep">/</span>
  <span class="sub">каталог экосистемы</span>
  <nav class="toc" aria-label="Разделы">
    <a href="#labs"><span class="toc-n">01</span>лаборатории</a>
    <a href="#packages"><span class="toc-n">02</span>пакеты</a>
    <a href="#patterns"><span class="toc-n">03</span>паттерны</a>
    <a href="#map"><span class="toc-n">04</span>карта</a>
    <a href="#orchestrator"><span class="toc-n">05</span>план</a>
  </nav>
  <span class="spacer"></span>
  <!-- На узких экранах панели не прячутся, а открываются как drawer (UI-10). -->
  <button class="btn panel-toggle" type="button" data-open="panel-end" aria-haspopup="dialog" aria-expanded="false">
    ${icon('file-text', { label: 'Инспектор' })}<span class="btn-text">Инспектор</span>
  </button>
  <div class="seg" role="group" aria-label="Тема">
    <button class="btn" data-theme-set="system" aria-pressed="true">Система</button>
    <button class="btn" data-theme-set="dark" aria-pressed="false">Тёмная</button>
    <button class="btn" data-theme-set="light" aria-pressed="false">Светлая</button>
  </div>
</header>

<div class="frame">

  <main class="work">
    ${summaryPanel}
    <section class="section" id="labs">
      <div class="section-head"><span class="label">реестр лабораторий</span><span class="spacer"></span><span class="count">${labList.filter((l) => l.active !== false).length} в составе · ${labList.length} всего</span></div>
      <div class="body body-flush table-scroll">
        <table>
          <thead><tr><th>id</th><th>название</th><th>домен</th><th>стадия</th><th>берёт</th><th>агент</th><th>ревью</th></tr></thead>
          <tbody>${labRows}</tbody>
        </table>
      </div>
    </section>

    ${pkgSection}

    <section class="section" id="patterns">
      <div class="section-head"><span class="label">паттерны</span><span class="spacer"></span><span class="count">${patList.length}</span></div>
      <div class="body body-flush table-scroll">
        <table>
          <thead><tr><th>id</th><th>паттерн</th><th>статус</th><th>зрелость</th><th>adopters</th></tr></thead>
          <tbody>${patRows}</tbody>
        </table>
      </div>
    </section>

    <section class="section" id="map">
      <div class="section-head">
        <span class="label">${icon('network')}карта заимствований</span>
        <span class="spacer"></span>
        <span class="count">кто у кого берёт паттерны</span>
      </div>
      <div class="body map-scroll">
        <svg viewBox="0 0 ${W} ${mapH}" role="img" aria-label="Граф: лаборатории используют паттерны" color="var(--lab-color-ink)">
          ${stageHeads}
          ${edgesSvg.join('\n')}
          ${labSvg}
          ${patSvg}
        </svg>
      </div>
    </section>

    ${orchestratorPanel}
  </main>

  <aside class="panel panel-end" id="panel-end" aria-label="Инспектор">
  <div class="panel-head drawer-only"><span class="label">инспектор</span><span class="spacer"></span><button class="btn icon-only drawer-close" type="button" data-close aria-label="Закрыть инспектор">${icon('x')}</button></div>
    <div class="panel-head"><span class="label">инспектор</span></div>
    <div class="inspector">${inspector}</div>
  </aside>
</div>

<footer class="statusbar">
  <span>${labList.filter((l) => l.active !== false).length}/${labList.length} в составе</span>
  <span>${patList.length} паттернов</span>
  <span>${graph.edges.length} связей</span>
  <span class="spacer"></span>
  <span class="${problems.length ? 'warn-text' : 'ok-text'}">${problems.length ? iconStatus('warn') + ' ' + problems.join(' · ') : iconStatus('ok') + ' гейты пройдены'}</span>
  <span>UI-01…UI-10 · LABS 0.5.1</span>
</footer>

<!-- Иконки для меню: те же lucide, встроенные в документ (без сети). -->
<template id="icon-package">${icon('package', { size: 14 })}</template>
<template id="icon-file-text">${icon('file-text', { size: 14 })}</template>
<template id="icon-check">${icon('check', { size: 14 })}</template>
<template id="icon-arrow-up-right">${icon('arrow-up-right', { size: 14 })}</template>
<template id="icon-info">${icon('info', { size: 14 })}</template>
<template id="icon-terminal">${icon('terminal', { size: 14 })}</template>
<template id="icon-layers">${icon('layers', { size: 14 })}</template>

<div class="menu-layer" id="menu-layer" role="presentation">
  <div class="menu" id="menu-lab" role="menu" aria-label="Действия с лабораторией" hidden></div>
  <div class="menu" id="menu-pattern" role="menu" aria-label="Действия с паттерном" hidden></div>
  <div class="menu" id="menu-general" role="menu" aria-label="Действия с каталогом" hidden></div>
</div>

<script>
  /* UI-02: переключатель темы. */
  var root = document.documentElement;
  function applyTheme(t) {
    if (t === 'system') root.removeAttribute('data-theme');
    else root.setAttribute('data-theme', t);
    try { localStorage.setItem('lab.theme', t); } catch (e) {}
    document.querySelectorAll('[data-theme-set]').forEach(function (b) {
      b.setAttribute('aria-pressed', b.getAttribute('data-theme-set') === t ? 'true' : 'false');
    });
  }
  var saved = 'system';
  try { saved = localStorage.getItem('lab.theme') || 'system'; } catch (e) {}
  applyTheme(saved);
  document.querySelectorAll('[data-theme-set]').forEach(function (b) {
    b.addEventListener('click', function () { applyTheme(b.getAttribute('data-theme-set')); });
  });

  /* Навигация: выбор лаборатории ведёт в адрес (P-0003), а не в локальное состояние. */
  function selectLab(id) {
    var url = new URL(location.href);
    url.searchParams.set('sel', id);
    location.href = url.toString();
  }
  document.querySelectorAll('[data-lab]').forEach(function (el) {
    el.addEventListener('click', function () { selectLab(el.getAttribute('data-lab')); });
    el.addEventListener('keydown', function (e) {
      if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); selectLab(el.getAttribute('data-lab')); }
    });
  });

  /* ---------- контекстные меню (LABS: доступны и мышью, и касанием) ----------
     Правило: правый клик — мышь, долгое нажатие (520 мс) — касание,
     Shift+F10 и клавиша «Меню» — клавиатура. Один и тот же набор действий,
     ни одно из них не доступно только одним способом ввода. */
  var layer = document.getElementById('menu-layer');
  var openMenu = null;
  // После touchstart браузер шлёт синтетический click. Без этой отметки он
  // закрывал бы меню в том же кадре — на касании меню мигало и исчезало.
  var openedAt = 0;

  function menuItems(kind, id) {
    var sel = new URL(location.href).searchParams.get('sel');
    var href = new URL(location.href);
    href.searchParams.delete('sel');
    href.hash = '';
    var link = href.toString();
    if (kind === 'general') {
      // Меню пустого места: то, что не привязано к строке.
      return [
        { label: 'Тёмная тема', icon: 'info', act: function () { applyTheme('dark'); } },
        { label: 'Светлая тема', icon: 'info', act: function () { applyTheme('light'); } },
        { label: 'Системная тема', icon: 'info', act: function () { applyTheme('system'); } },
        { label: 'Перезагрузить', icon: 'terminal', act: function () { location.reload(); } }
      ];
    }
    if (kind === 'pattern') {
      // Паттерн — не лаборатория: «выбрать» к нему неприменимо.
      return [
        { label: 'Скопировать ссылку на паттерн', icon: 'arrow-up-right', act: function () {
            var u = new URL(link); u.hash = '#pattern-' + id; copy(u.toString());
          } },
        { label: 'Показать в реестре', icon: 'file-text', act: function () {
            var u = new URL(link); u.hash = '#patterns'; location.href = u.toString();
          } },
        { label: 'Кто использует', icon: 'layers', act: function () {
            var u = new URL(link); u.hash = '#patterns'; location.href = u.toString();
          } }
      ];
    }
    return [
      { label: 'Выбрать', icon: 'check', disabled: sel === id, act: function () { selectLab(id); } },
      { label: 'Открыть в каталоге', icon: 'package', act: function () { selectLab(id); } },
      { label: 'Скопировать ссылку', icon: 'arrow-up-right', act: function () {
          var u = new URL(link); u.searchParams.set('sel', id); copy(u.toString());
        } },
      { label: 'Показать в реестре', icon: 'file-text', act: function () {
          var u = new URL(link); u.searchParams.set('sel', id); u.hash = '#labs'; location.href = u.toString();
        } }
    ];
  }

  function copy(text) {
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).catch(function () {});
    }
  }

  function closeMenu() {
    if (!openMenu) return;
    openMenu.hidden = true;
    openMenu = null;
    layer.classList.remove('open');
    document.querySelectorAll('[aria-haspopup="menu"][aria-expanded="true"]').forEach(function (el) {
      el.setAttribute('aria-expanded', 'false');
    });
  }

  function positionMenu(menu, x, y) {
    menu.hidden = false;
    menu.style.setProperty('--menu-x', x + 'px');
    menu.style.setProperty('--menu-y', y + 'px');
    var r = menu.getBoundingClientRect();
    var vw = window.innerWidth, vh = window.innerHeight;
    // Не выходить за экран: при нехватке места меню разворачивается внутрь.
    if (r.right > vw) menu.style.setProperty('--menu-x', Math.max(4, x - r.width) + 'px');
    if (r.bottom > vh) menu.style.setProperty('--menu-y', Math.max(4, y - r.height) + 'px');
  }

  function showMenu(kind, id, x, y, anchor) {
    closeMenu();
    var menu = document.getElementById(kind === 'pattern' ? 'menu-pattern' : kind === 'general' ? 'menu-general' : 'menu-lab');
    var items = menuItems(kind, id);
    menu.innerHTML = items.map(function (it, i) {
      return '<button class="menu-item" role="menuitem" tabindex="-1" data-i="' + i + '"' + (it.disabled ? ' aria-disabled="true"' : '') + '>' +
        (it.icon ? iconInline(it.icon) : '') + '<span>' + it.label + '</span></button>';
    }).join('');
    menu.querySelectorAll('.menu-item').forEach(function (b) {
      b.addEventListener('click', function () {
        var it = items[Number(b.getAttribute('data-i'))];
        closeMenu();
        if (it && !it.disabled) it.act();
      });
    });
    layer.classList.add('open');
    openMenu = menu;
    openedAt = Date.now();
    if (anchor) anchor.setAttribute('aria-expanded', 'true');
    positionMenu(menu, x, y);
    var first = menu.querySelector('.menu-item:not([aria-disabled="true"])');
    if (first) first.focus({ preventScroll: true });
  }

  function iconInline(name) {
    var el = document.querySelector('template#icon-' + name);
    return el ? el.innerHTML : '';
  }

  function bindContext(el, kind, id) {
    el.addEventListener('contextmenu', function (e) {
      e.preventDefault();
      showMenu(kind, id, e.clientX, e.clientY, el);
    });
    el.addEventListener('keydown', function (e) {
      if ((e.key === 'F10' && e.shiftKey) || e.key === 'ContextMenu') {
        e.preventDefault();
        var r = el.getBoundingClientRect();
        showMenu(kind, id, r.left + 12, r.top + r.height, el);
      }
    });
    // Долгое нажатие: касание без отдельной кнопки «меню».
    var timer = null;
    var start = null;
    el.addEventListener('touchstart', function (e) {
      var t = e.touches[0];
      start = { x: t.clientX, y: t.clientY };
      timer = setTimeout(function () {
        timer = null;
        showMenu(kind, id, t.clientX, t.clientY, el);
        if (navigator.vibrate) navigator.vibrate(8);
      }, 520);
    }, { passive: true });
    // Заметный сдвиг пальца — это прокрутка списка, а не удержание.
    el.addEventListener('touchmove', function (e) {
      if (!start) return;
      var t = e.touches[0];
      // Порог дрожания пальца: половина минимальной сенсорной цели из стандарта.
      var tol = 22;
      if (Math.abs(t.clientX - start.x) > tol || Math.abs(t.clientY - start.y) > tol) {
        if (timer) { clearTimeout(timer); timer = null; }
      }
    }, { passive: true });
    var cancel = function () { if (timer) { clearTimeout(timer); timer = null; } };
    el.addEventListener('touchend', cancel);
    el.addEventListener('touchmove', cancel);
    el.addEventListener('touchcancel', cancel);
  }

  // Меню доступно на всех строках — и в каталоге, и в таблицах реестра.
  document.querySelectorAll('[data-lab]').forEach(function (el) {
    el.setAttribute('aria-haspopup', 'menu');
    el.setAttribute('aria-expanded', 'false');
    bindContext(el, 'lab', el.getAttribute('data-lab'));
  });
  document.querySelectorAll('[data-pattern]').forEach(function (el) { bindContext(el, 'pattern', el.getAttribute('data-pattern')); });

  // Пустое место каталога: общее меню (тема, обновление).
  document.addEventListener('contextmenu', function (e) {
    if (e.target.closest('[data-lab],[data-pattern],.menu')) return;
    e.preventDefault();
    showMenu('general', null, e.clientX, e.clientY, null);
  });

  // Переход по #pattern-… выделяет строку: ссылка должна приводить к цели.
  function highlightHash() {
    var id = location.hash.replace('#', '');
    if (!id || id.indexOf('pattern-') !== 0) return;
    var row = document.getElementById(id);
    if (!row) return;
    row.classList.add('target');
    row.scrollIntoView({ block: 'center', behavior: 'smooth' });
  }
  window.addEventListener('hashchange', highlightHash);
  highlightHash();

  document.addEventListener('click', function (e) {
    // Эхо-клик сразу после открытия касанием — не считаем его «кликом мимо».
    if (Date.now() - openedAt < 350) return;
    if (!e.target.closest('.menu')) closeMenu();
  });
  document.addEventListener('keydown', function (e) { if (e.key === 'Escape') { closeMenu(); closeDrawers(); } });
  window.addEventListener('resize', closeMenu);
  window.addEventListener('scroll', closeMenu, true);

  /* ---------- drawer: панели на узких экранах ----------
     Не прячем содержимое, а показываем его поверх — с фокусом-ловушкой
     и закрытием по Esc, клику вне и свайпу. */
  function closeDrawers() {
    document.querySelectorAll('.drawer-open').forEach(function (el) {
      el.classList.remove('drawer-open');
      var panel = document.getElementById(el.id);
      if (panel) panel.setAttribute('aria-modal', 'false');
    });
    document.body.classList.remove('has-drawer');
    document.querySelectorAll('[data-open]').forEach(function (b) { b.setAttribute('aria-expanded', 'false'); });
  }

  document.querySelectorAll('[data-open]').forEach(function (btn) {
    btn.addEventListener('click', function () {
      var panel = document.getElementById(btn.getAttribute('data-open'));
      if (!panel) return;
      var isOpen = panel.classList.contains('drawer-open');
      closeDrawers();
      if (!isOpen) {
        panel.classList.add('drawer-open');
        panel.setAttribute('aria-modal', 'true');
        document.body.classList.add('has-drawer');
        btn.setAttribute('aria-expanded', 'true');
        var f = panel.querySelector('button, [tabindex], a');
        if (f) f.focus({ preventScroll: true });
      }
    });
  });

  document.querySelectorAll('[data-close]').forEach(function (b) {
    b.addEventListener('click', closeDrawers);
  });

  // Ловушка фокуса: пока drawer открыт, Tab не должен уводить в затемнённую страницу.
  document.addEventListener('keydown', function (e) {
    if (e.key !== 'Tab') return;
    var open = document.querySelector('.drawer-open');
    if (!open) return;
    // Не только кнопки: в инспекторе есть ссылка на репозиторий,
    // и Tab должен доходить до неё так же, как до кнопок.
    var focusables = open.querySelectorAll('a[href], button:not([disabled]), input, select, textarea, [tabindex]:not([tabindex="-1"])');
    if (!focusables.length) return;
    var first = focusables[0], last = focusables[focusables.length - 1];
    if (e.shiftKey && document.activeElement === first) { e.preventDefault(); last.focus(); }
    else if (!e.shiftKey && document.activeElement === last) { e.preventDefault(); first.focus(); }
  });

  // Клик по затемнению закрывает drawer.
  document.addEventListener('click', function (e) {
    if (!document.body.classList.contains('has-drawer')) return;
    if (e.target.closest('.panel')) return;
    if (e.target.closest('[data-open]')) return;
    closeDrawers();
  });
</script>
</body>
</html>`;
}

function cmdServe() {
  const { errors } = validate();
  if (errors.length) {
    console.error(C.red('Сервер не запущен: сначала исправь ошибки `npm run validate`.'));
    process.exitCode = 1;
    return;
  }
  const port = Number(process.env.PORT || 4173);
  const cssPath = path.join(DIRS.catalog, 'catalog.css');
  const server = http.createServer((req, res) => {
    const url = new URL(req.url, 'http://localhost');
    if (url.pathname === '/' || url.pathname === '/index.html') {
      // Пересобираем на каждый запрос: реестр мог измениться, а сервер — живой.
      const { graph } = validate();
      res.writeHead(200, { 'content-type': 'text/html; charset=utf-8', 'cache-control': 'no-store' });
      res.end(renderCatalog(graph, { selected: url.searchParams.get('sel') }));
      return;
    }
    if (url.pathname === '/tokens.css') {
      const tokensPath = path.join(ROOT, 'standards', 'tokens', 'tokens.css');
      if (!fs.existsSync(tokensPath)) {
        res.writeHead(404, { 'content-type': 'text/plain; charset=utf-8' });
        res.end('standards/tokens/tokens.css отсутствует — стандарт не синхронизирован');
        return;
      }
      res.writeHead(200, { 'content-type': 'text/css; charset=utf-8', 'cache-control': 'no-store' });
      res.end(fs.readFileSync(tokensPath, 'utf8'));
      return;
    }
    if (url.pathname === '/catalog.css') {
      if (!fs.existsSync(cssPath)) {
        res.writeHead(404, { 'content-type': 'text/plain; charset=utf-8' });
        res.end('catalog.css отсутствует');
        return;
      }
      res.writeHead(200, { 'content-type': 'text/css; charset=utf-8', 'cache-control': 'no-store' });
      res.end(fs.readFileSync(cssPath, 'utf8'));
      return;
    }
    if (url.pathname.startsWith('/icons/')) {
      // Иконки инлайнятся в HTML, но набор должен быть доступен и файлом:
      // лаборатория может забрать lucide-local отсюда, а не с CDN.
      const name = path.basename(url.pathname);
      const file = path.join(DIRS.catalog, 'icons', name);
      const inside = file.startsWith(path.join(DIRS.catalog, 'icons'));
      if (!inside || !fs.existsSync(file) || !/\.(svg|txt)$|LICENSE$/.test(name)) {
        res.writeHead(404, { 'content-type': 'text/plain; charset=utf-8' });
        res.end('icon not found');
        return;
      }
      const type = name.endsWith('.svg') ? 'image/svg+xml' : 'text/plain';
      res.writeHead(200, { 'content-type': `${type}; charset=utf-8`, 'cache-control': 'public, max-age=3600' });
      res.end(fs.readFileSync(file));
      return;
    }
    if (url.pathname.startsWith('/fonts/')) {
      const file = path.join(DIRS.catalog, 'fonts', path.basename(url.pathname));
      if (!file.startsWith(path.join(DIRS.catalog, 'fonts')) || !fs.existsSync(file)) {
        res.writeHead(404, { 'content-type': 'text/plain; charset=utf-8' });
        res.end('font not found');
        return;
      }
      res.writeHead(200, { 'content-type': 'font/woff2', 'cache-control': 'public, max-age=31536000, immutable' });
      res.end(fs.readFileSync(file));
      return;
    }
    if (url.pathname === '/for-agents.json' || url.pathname === '/agents') {
      // Единственный адрес, который дают агенту. Собирается на каждый запрос.
      const { graph } = validate();
      res.writeHead(200, { 'content-type': 'application/json; charset=utf-8', 'cache-control': 'no-store' });
      res.end(JSON.stringify(buildForAgents(graph), null, 2));
      return;
    }
    if (url.pathname === '/AGENTS.md') {
      // Указатель для агента — тот же файл, что в корне репозитория.
      const file = path.join(ROOT, 'AGENTS.md');
      if (!fs.existsSync(file)) {
        res.writeHead(404, { 'content-type': 'text/plain; charset=utf-8' });
        res.end('AGENTS.md отсутствует');
        return;
      }
      res.writeHead(200, { 'content-type': 'text/markdown; charset=utf-8', 'cache-control': 'no-store' });
      res.end(fs.readFileSync(file, 'utf8'));
      return;
    }
    if (url.pathname === '/labs.json') {
      const { graph } = validate();
      res.writeHead(200, { 'content-type': 'application/json; charset=utf-8', 'cache-control': 'no-store' });
      res.end(JSON.stringify(graph, null, 2));
      return;
    }
    res.writeHead(404, { 'content-type': 'text/plain; charset=utf-8' });
    res.end('not found');
  });
  server.listen(port, '0.0.0.0', () => {
    console.log(C.green(`✓ каталог на http://0.0.0.0:${port}`));
  });
}

/**
 * UI-07: контраст WCAG 2.2 AA проверяется автоматически, как в standards/tools/build.mjs.
 * Текстовые токены к bg/panel/raise ≥ 4.5; control к bg/panel ≥ 3; accent-ink на accent ≥ 4.5.
 */
function srgb(c) {
  const v = c / 255;
  return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
}
function luminance(hex) {
  const h = hex.replace('#', '');
  const [r, g, b] = [0, 2, 4].map((i) => srgb(parseInt(h.slice(i, i + 2), 16)));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}
function contrast(a, b) {
  const [l1, l2] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (l1 + 0.05) / (l2 + 0.05);
}

const THEMES = {
  dark: {
    bg: '#0c0d0e', panel: '#111214', raise: '#17191b', control: '#62686e',
    ink: '#d8dbde', 'ink-strong': '#f3f4f5', 'ink-muted': '#a3a9af', 'ink-faint': '#80868c',
    accent: '#ff6a1a', 'accent-ink': '#0c0d0e', warn: '#e0a43a', danger: '#f87171', ok: '#4ade80',
  },
  light: {
    bg: '#f6f6f7', panel: '#ffffff', raise: '#eceef1', control: '#80858d',
    ink: '#16181d', 'ink-strong': '#0b0c0e', 'ink-muted': '#52575e', 'ink-faint': '#62676f',
    accent: '#b4390a', 'accent-ink': '#ffffff', warn: '#9a5306', danger: '#b91c1c', ok: '#147a3a',
  },
};

export function checkContrast() {
  const errors = [];
  const checked = [];
  for (const [themeName, t] of Object.entries(THEMES)) {
    for (const surface of ['bg', 'panel', 'raise']) {
      for (const ink of ['ink', 'ink-strong', 'ink-muted', 'ink-faint', 'warn', 'danger', 'ok']) {
        const ratio = contrast(t[ink], t[surface]);
        checked.push({ themeName, pair: `${ink} на ${surface}`, ratio, need: 4.5 });
        if (ratio < 4.5) errors.push(`${themeName}: ${ink} на ${surface} = ${ratio.toFixed(2)} < 4.5`);
      }
    }
    for (const surface of ['bg', 'panel']) {
      const ratio = contrast(t.control, t[surface]);
      checked.push({ themeName, pair: `control на ${surface}`, ratio, need: 3 });
      if (ratio < 3) errors.push(`${themeName}: control на ${surface} = ${ratio.toFixed(2)} < 3`);
    }
    const accentRatio = contrast(t['accent-ink'], t.accent);
    checked.push({ themeName, pair: 'accent-ink на accent', ratio: accentRatio, need: 4.5 });
    if (accentRatio < 4.5) errors.push(`${themeName}: accent-ink на accent = ${accentRatio.toFixed(2)} < 4.5`);
  }
  return { errors, checked };
}

function cmdContrast() {
  const { errors, checked } = checkContrast();
  const worst = [...checked].sort((a, b) => a.ratio - a.need - (b.ratio - b.need)).slice(0, 6);
  console.log(C.bold('Контраст токенов (UI-07, WCAG 2.2 AA)'));
  for (const c of worst) {
    const pass = c.ratio >= c.need;
    console.log(`  ${pass ? C.green('✓') : C.red('✗')} ${c.themeName.padEnd(5)} ${c.pair.padEnd(30)} ${c.ratio.toFixed(2)} : 1  (нужно ≥ ${c.need})`);
  }
  console.log(`\n${errors.length ? C.red('✗ не прошло') : C.green('✓ прошло')} · проверено пар: ${checked.length}, нарушений: ${errors.length}`);
  for (const e of errors) console.log(`  ${TAG.error} ${e}`);
  process.exitCode = errors.length ? 1 : 0;
}


// ---------------- оркестратор ----------------

const LEVEL = { error: C.red('ERR '), warn: C.yellow('WARN'), info: C.dim('INFO') };
const PRIO = { P0: C.red('P0'), P1: C.yellow('P1'), P2: C.dim('P2') };

/** Собирает аудит всех лабораторий. При отсутствии gh работает в офлайн-режиме. */
function runAudit() {
  const { graph, warnings, errors } = validate();
  const std = ghAvailable();
  let mirrorManifest = null;
  const manifestPath = path.join(ROOT, 'standards', 'manifest.json');
  if (fs.existsSync(manifestPath)) {
    try {
      mirrorManifest = readJson(manifestPath);
    } catch {
      mirrorManifest = null;
    }
  }
  if (!std.available) {
    return { online: false, error: std.error, audit: [], actions: [], health: null, graph, warnings, errors };
  }
  const audit = (graph.labs || []).map((lab) =>
    auditLab({ ...lab, usesPatterns: lab.usesPatterns || [] }, { mirrorManifest })
  );
  // Скан организации: без него план слеп к тому, чего нет в реестре.
  const knownRepos = (graph.labs || []).map((l) => l.repo).filter(Boolean);
  let org = null;
  try {
    org = scanOrganization('Ulyanique', knownRepos);
  } catch {
    org = null; // скан не должен валить аудит
  }

  const actions = buildPlan({ audit, validateResult: { warnings }, labs: graph.labs, graph, org });
  const health = healthSummary({ audit, actions });
  return { online: true, quota: std, audit, actions, health, graph, warnings, errors };
}

function cmdAudit() {
  const r = runAudit();
  console.log(C.bold('Аудит экосистемы LABS'));
  console.log(C.dim(`источник факта: GitHub API · реестр: registry/labs/ · стандарт: v${MANIFEST_VERSION ?? '?'}`));
  if (!r.online) {
    console.log(`\n${C.yellow('⚠ офлайн-режим')}: GitHub недоступен (${r.error}).`);
    console.log('  Аудит фактов пропущен. Проверки реестра доступны: npm run validate');
    process.exitCode = 0;
    return;
  }
  console.log(C.dim(`квота GitHub: ${r.quota.remaining}/${r.quota.limit}`));
  console.log('');
  console.log(C.bold('  id          репо  стандарт  тесты  CI   лицензия  коммит'));
  for (const a of r.audit) {
    const mark = (ok) => (ok ? C.green('✓') : C.red('✗'));
    const days = a.staleDays === null ? '—' : `${a.staleDays}д`;
    console.log(
      `  ${a.id.padEnd(11)} ${mark(a.reachable) ? (a.reachable ? '✓' : '✗') : ''}     ` +
        `${mark(a.hasSharedMirror)}        ${mark(a.hasTests)}    ${mark(a.hasCi)}   ` +
        `${(a.license ?? '—').padEnd(8)} ${days}`
    );
  }
  const findings = r.audit.flatMap((a) => a.findings.map((f) => ({ ...f, lab: a.id })));
  if (findings.length) {
    console.log(`\n${C.bold('Находки')} ${C.dim(`(${findings.length})`)}`);
    for (const f of findings) console.log(`  ${LEVEL[f.level] || '     '} ${f.lab.padEnd(11)} ${f.text}`);
  }
  const h = r.health;
  console.log(`\n${C.bold('Состояние')}`);
  console.log(`  лабораторий: ${h.labs} · доступно: ${h.reachable} · со стандартом: ${h.withStandardsMirror} · с тестами: ${h.withTests} · с CI: ${h.withCi}`);
  console.log(`  действий: ${PRIO.P0} ${h.actions.P0} · ${PRIO.P1} ${h.actions.P1} · ${PRIO.P2} ${h.actions.P2}`);
  if (h.actions.P0 > 0) process.exitCode = 1;
}

function cmdPlan({ write = false } = {}) {
  const r = runAudit();
  if (!r.online) {
    console.error(C.yellow('⚠ офлайн: план не может опираться на факты. Запусти при доступном GitHub.'));
    process.exitCode = 2;
    return;
  }
  console.log(C.bold('План действий — приоритет исполнения'));
  for (const a of r.actions) {
    console.log(`\n  ${PRIO[a.priority]} ${C.bold(a.id)} · ${a.title}`);
    console.log(`     ${C.dim('почему:')} ${a.why}`);
    console.log(`     ${C.dim('тип:')} ${a.kind} · ${C.dim('усилие:')} ${a.effort} · ${C.dim('цель:')} ${a.target}`);
  }
  const byKind = {};
  for (const a of r.actions) byKind[a.kind] = (byKind[a.kind] || 0) + 1;
  console.log(`\n${C.dim('по типам:')} ${Object.entries(byKind).map(([k, v]) => `${k} ${v}`).join(' · ')}`);
  if (write) {
    const payload = {
      generatedAt: new Date().toISOString(),
      source: 'GitHub API',
      health: r.health,
      actions: r.actions,
      audit: r.audit.map((a) => ({ id: a.id, repo: a.repo, reachable: a.reachable, findings: a.findings })),
    };
    fs.mkdirSync(DIRS.catalog, { recursive: true });
    fs.writeFileSync(path.join(DIRS.catalog, 'plan.json'), JSON.stringify(payload, null, 2) + '\n');
    console.log(`\n${C.green('✓')} план записан: catalog/plan.json`);
  }
}

function cmdRun({ apply = false } = {}) {
  const r = runAudit();
  if (!r.online) {
    console.error(C.yellow('⚠ офлайн: исполнять нечего, факты недоступны.'));
    process.exitCode = 2;
    return;
  }
  const mode = apply ? 'apply' : 'dry';
  const results = executePlan(r.actions, { mode, registryDir: DIRS.labs, patternsDir: DIRS.patterns });
  console.log(C.bold(`Исполнение плана — режим ${apply ? C.red('APPLY') : C.green('DRY-RUN')}`));
  if (!apply) console.log(C.dim('  по умолчанию ничего не меняется. Реальные изменения — только --apply.'));
  const byStatus = {};
  for (const x of results) byStatus[x.status] = (byStatus[x.status] || 0) + 1;
  for (const x of results) {
    const tag =
      x.status === 'dry-run' ? C.dim('DRY ') :
      x.status === 'ready' ? C.green('READY') :
      x.status === 'blocked' ? C.yellow('HOLD') :
      x.status === 'applied' ? C.green('DONE') : C.yellow('MAN ');
    console.log(`  ${tag} ${x.id} ${x.code} — ${x.text}`);
  }
  console.log(`\n${C.dim('итого:')} ${Object.entries(byStatus).map(([k, v]) => `${k} ${v}`).join(' · ')}`);
  if (byStatus.applied) {
    console.log(C.green('\n✓ изменения внесены локально. Пересобери каталог: npm run build && npm test'));
  }
  if (byStatus.blocked) {
    console.log(C.dim('\nHOLD = ждёт подтверждения владельца лаборатории. Это намеренное ограничение, не ошибка.'));
  }
}

/**
 * sync — read-only план сверки standards/ со снимком Drive.
 * Контракт labs.sync-tool/1: ничего не пишет, только печатает план и код.
 */
function cmdSync(args) {
  const remoteIdx = args.indexOf('--remote');
  const remotePath = remoteIdx >= 0 ? args[remoteIdx + 1] : null;
  if (!remotePath) {
    console.error('Использование: npm run sync -- --remote out/labs/drive-snapshot.json');
    process.exitCode = 1;
    return;
  }

  const resolved = path.resolve(DIRS.root, remotePath);
  let raw;
  try {
    raw = readJson(resolved);
  } catch (e) {
    console.error(`не прочитан снимок ${remotePath}: ${e.message}`);
    process.exitCode = 1;
    return;
  }

  const manifest = readJson(path.join(DIRS.standards, 'manifest.json'));
  const snapshot = raw.schema === 'labs.drive-snapshot/1' ? raw : normalizeSnapshot(raw);
  const plan = buildSyncPlan({ root: DIRS.standards, manifest, snapshot });

  const outPath = path.join(DIRS.root, 'out', 'labs', 'sync-plan.json');
  fs.mkdirSync(path.dirname(outPath), { recursive: true });
  fs.writeFileSync(outPath, JSON.stringify(plan, null, 2) + '\n');

  console.log(`\n${C.bold('Сверка стандарта')} · снимок от ${plan.snapshot.observedAt || '?'}`);
  console.log(
    `  файлов ${plan.totals.files} · без изменений ${C.green(String(plan.totals.unchanged))} · требуют review ${C.yellow(String(plan.totals.review))}`
  );

  const show = plan.actions.filter((a) => a.status !== 'unchanged');
  if (show.length) {
    console.log('');
    for (const a of show) {
      const mark = a.status === 'conflict' ? C.red('CONF') : C.yellow('REVIEW');
      console.log(`  ${mark} ${a.file.padEnd(28)} ${a.status}${a.reason ? ` — ${a.reason}` : ''}`);
    }
  }

  if (plan.errors.length) {
    for (const e of plan.errors) console.log(`  ${C.red('ERR')} ${e}`);
  }
  if (plan.caveat) console.log(`  ${C.yellow('!')} ${plan.caveat}`);

  console.log(`\n  план: out/labs/sync-plan.json · decision: ${plan.decision}`);
  console.log(`  ${C.dim('план — не разрешение на запись: нужен ручной review и проверка байтов после обмена')}`);

  process.exitCode = exitCodeFor(plan);
}

/**
 * org — гигиена реестра: что существует в организации и чего реестр не видит.
 * Реестр отвечает «что мы знаем»; эта команда — «чего мы не знаем».
 */
function cmdOrg() {
  const { labs } = validate();
  const owner = 'Ulyanique';
  const known = labs.map((l) => l.doc?.metadata?.links?.repo || '').filter(Boolean);

  const scan = scanOrganization(owner, known);
  const ideas = classifyUnregistered(scan.unregistered);
  const { pending, history } = summarizeIdeas(ideas, labs.map((l) => l.doc?.metadata?.id).filter(Boolean));

  console.log(`\n${C.bold('Организация')} ${owner} · репозиториев ${scan.total}`);
  console.log(`  собственных ${scan.own.length} · форков ${scan.forks.length}`);
  console.log(
    `  идей в реестре ${C.green(String(scan.own.length - scan.unregistered.length))} · версий-истории ${history.reduce((n, i) => n + i.versions.length, 0)} · требуют решения ${C.yellow(String(pending.length))}`
  );

  if (scan.orphans.length) {
    console.log(`\n${C.red('Реестр ссылается на несуществующее:')}`);
    for (const o of scan.orphans) console.log(`  ${C.red('ERR')} ${o}`);
  }

  if (history.length) {
    console.log(`\n${C.bold('История')} ${C.dim('версии уже зарегистрированных идей — не долг')}`);
    for (const i of history) {
      const vs = i.versions.map((v) => `proto-${v.version}`).join(' → ');
      console.log(`  ${i.name.padEnd(26)} ${C.dim(`${vs}  · идея в реестре`)}`);
    }
  }

  if (pending.length) {
    console.log(`\n${C.bold('Требуют решения')}`);
    for (const f of pending) {
      if (f.kind === 'idea') {
        const vs = f.versions.map((v) => `proto-${v.version}`).join(' → ');
        const live = f.versions[f.versions.length - 1];
        console.log(`  ${f.name.padEnd(26)} ${vs}   ${C.dim(`свежая ${live.pushedAt}, ${live.size} КБ`)}`);
      } else {
        console.log(`  ${f.name.padEnd(26)} ${C.dim('отдельный репозиторий')}`);
      }
    }
    console.log(C.dim('\n  proto-N — версии одной идеи, а не отдельные лаборатории. Идея регистрируется'))
    console.log(C.dim('  один раз (карточкой последней версии); ранние версии остаются историей.'));
  }

  // Форки — не лаборатории, но и не мусор: это взятые для изучения чужие
  // проекты (REPOSITORIES-USED предписывает именно так). Хаб не наблюдает
  // за ними, но обязан знать, что они есть.
  if (scan.forks.length) {
    const byOwner = new Map();
    for (const f of scan.forks) {
      const own = (f.parent || '?').split('/')[0];
      if (!byOwner.has(own)) byOwner.set(own, []);
      byOwner.get(own).push(f);
    }
    const top = [...byOwner.entries()].sort((a, b) => b[1].length - a[1].length);
    console.log(`\n${C.bold('Форки')} ${scan.forks.length} · это референсы, не лаборатории`);
    for (const [own, list] of top) {
      const names = list.map((f) => f.name).slice(0, 4).join(', ');
      const more = list.length > 4 ? `… +${list.length - 4}` : '';
      console.log(`  ${C.dim(own.padEnd(16))} ${list.length}  ${C.dim(`${names}${more}`)}`);
    }
    console.log(C.dim('  по REPOSITORIES-USED форк — изучение, а не принятие профиля'));
  }

  for (const f of scan.findings) {
    const tag = f.level === 'error' ? C.red('ERR') : f.level === 'warn' ? C.yellow('WARN') : C.dim('INFO');
    console.log(`\n  ${tag} ${f.text}`);
  }

  const outPath = path.join(DIRS.catalog, 'org.json');
  fs.writeFileSync(
    outPath,
    JSON.stringify(
      {
        schema: 'labs.org-scan/1',
        scannedAt: new Date().toISOString(),
        owner,
        total: scan.total,
        own: scan.own,
        forks: scan.forks,
        unregistered: scan.unregistered,
        ideas,
        history: history.map((i) => ({ name: i.name, versions: i.versions.map((v) => v.repo) })),
        pending: pending.map((i) => ({ name: i.name, kind: i.kind, versions: i.versions.map((v) => v.repo) })),
        orphans: scan.orphans,
      },
      null,
      2
    ) + '\n'
  );
  console.log(C.dim(`\n  снимок: catalog/org.json`));
}

/**
 * `lean` — измерение веса системы.
 *
 * Смысл: LABS не должен быть обузой. Цена входа измеряется, а не обсуждается.
 * Число, которое растёт без причины, — это долг, а не строгость.
 */
/**
 * `agents` — сверка заявок с репозиториями и выдача контракта для агента.
 *
 * Печатает короткий отчёт и пишет catalog/for-agents.json.
 * `--check` — только проверка, без записи (для CI).
 */
function cmdAgents({ check = false } = {}) {
  const { graph } = validate();
  const active = graph.labs.filter((l) => l.active !== false);
  const result = verifyProvides(active, { root: ROOT });

  console.log(`\n${C.bold('LABS · что можно взять')}\n`);
  let claimed = 0;
  let verified = 0;
  for (const r of result) {
    const parts = r.packages.map((p) => {
      claimed++;
      if (p.verified) verified++;
      return p.verified ? `${p.name} ${C.green('✔')} ${C.dim(p.how || p.path)}` : `${p.name} ${C.red('✘')}`;
    });
    console.log(`  ${r.lab.padEnd(10)} ${parts.join('  ')}`);
  }
  if (!claimed) console.log(`  ${C.dim('пакетов не заявлено')}`);

  console.log('');
  if (verified === claimed) {
    console.log(`  ${C.green('✓')} все ${claimed} заявленных пакетов найдены в репозиториях`);
  } else {
    console.log(`  ${C.yellow('▲')} найдено ${verified} из ${claimed}: остальное — заявки, а не факты`);
    console.log(`  ${C.dim('агент увидит verified=false и не будет брать несуществующее')}`);
  }

  if (!check) {
    const json = JSON.stringify(buildForAgents(graph, { verified: result }), null, 2) + '\n';
    fs.writeFileSync(path.join(DIRS.catalog, 'for-agents.json'), json);
    console.log(`\n  ${C.dim('catalog/for-agents.json обновлён')}`);
  }
  process.exitCode = verified === claimed ? 0 : 1;
}

function cmdLean() {
  const { labs } = loadLabs();
  const schema = JSON.parse(fs.readFileSync(path.join(ROOT, 'schemas', 'lab.schema.json'), 'utf8'));
  const hubSrc = fs.readFileSync(path.join(ROOT, 'scripts', 'hub.mjs'), 'utf8');
  const orchSrc = fs.readFileSync(path.join(ROOT, 'scripts', 'orchestrator.mjs'), 'utf8');
  const code = hubSrc + orchSrc;

  // 1. Поля схемы, которые никто не читает в коде.
  const dead = [];
  const walk = (node, trail = []) => {
    if (!node || typeof node !== 'object') return;
    for (const [key, val] of Object.entries(node.properties || {})) {
      const here = [...trail, key];
      const ref = new RegExp(`\\b${key}\\b`);
      if (!ref.test(code)) dead.push(here.join('.'));
      walk(val, here);
    }
  };
  walk(schema);

  // 2. Обязательные поля: каждый входной билет должен что-то давать.
  // apiVersion/kind — конверт формата, не работа автора. Считаем только то,
  // что лаборатория обязана придумать сама.
  const envelope = new Set(['apiVersion', 'kind']);
  const required = [
    ...(schema.required || []).filter((k) => !envelope.has(k)),
    ...((schema.properties?.metadata?.required) || []).map((k) => `metadata.${k}`),
    ...((schema.properties?.spec?.required) || []).map((k) => `spec.${k}`)
  ];

  // 3. Вес карточек.
  const dir = path.join(ROOT, 'registry', 'labs');
  const files = fs.readdirSync(dir).filter((f) => f.endsWith('.yaml'));
  let lines = 0;
  for (const f of files) lines += fs.readFileSync(path.join(dir, f), 'utf8').split('\n').filter((l) => l.trim()).length;

  // 4. Приоритеты: тревога, которую нельзя выполнить, обесценивает тревогу.
  let actions = [];
  const planFile = path.join(ROOT, 'catalog', 'plan.json');
  if (fs.existsSync(planFile)) actions = JSON.parse(fs.readFileSync(planFile, 'utf8')).actions || [];
  const byPrio = actions.reduce((acc, a) => { const k = a.priority || '?'; acc[k] = (acc[k] || 0) + 1; return acc; }, {});
  const auto = actions.filter((a) => a.apply).length;
  // Что из плана — реальная работа лаборатории, а что вопрос к владельцу.
  const ownerActions = actions.filter((a) => a.ownerAction).length;
  const labActions = actions.length - ownerActions;

  console.log(`\n${C.bold('LABS · вес системы')}\n`);
  console.log(`  обязательных полей        ${required.length}   ${C.dim('каждое — входной билет')}`);
  console.log(`  карточек                  ${files.length}   ${C.dim(`в среднем ${Math.round(lines / files.length)} строк`)}`);
  console.log(`  полей без читателей       ${dead.length ? C.yellow(String(dead.length)) : C.green('0')}   ${C.dim('схема — не анкета')}`);
  if (dead.length) console.log(`  ${C.dim('  ' + dead.join(' · '))}`);
  console.log(`  действий в плане          ${actions.length}   ${C.dim(`авто ${auto} · на владельце ${ownerActions} · на лабораториях ${labActions}`)}`);
  console.log(`  приоритеты                ${Object.entries(byPrio).map(([k, v]) => `${k} ${v}`).join('  ')}`);

  // Гейты. Не «красиво», а «не хуже, чем было»: порог зафиксирован.
  const problems = [];
  if (dead.length) problems.push(`${dead.length} полей схемы никто не читает — они не должны быть обязательными`);
  const p1 = byPrio.P1 || 0;
  // Считаем только работу лабораторий: действия владельца не должны
  // выглядеть как чужие обязательства.
  if (labActions && p1 / labActions > 0.6) {
    problems.push(`P1 занимает ${p1} из ${labActions} — приоритет раздут, тревога обесценивается`);
  }
  // Порог: карточка без этих четырёх ничего не значит — id без имени не найти,
  // stage определяет обязательства. Всё сверх — уже анкета.
  if (required.length > 4) {
    problems.push(`обязательных полей ${required.length} — вход в реестр дороже, чем польза`);
  }

  if (problems.length) {
    console.log('');
    for (const pr of problems) console.log(`  ${C.yellow('▲')} ${pr}`);
  } else {
    console.log(`\n  ${C.green('✓')} система платит только за то, что работает`);
  }
  process.exitCode = problems.length ? 1 : 0;
}

function cmdHealth() {
  const r = runAudit();
  if (!r.online) {
    console.log(C.yellow('⚠ офлайн: показаны только проверки реестра'));
    const { errors, warnings } = validate();
    console.log(`  ошибок: ${errors.length} · предупреждений: ${warnings.length}`);
    process.exitCode = errors.length ? 1 : 0;
    return;
  }
  const h = r.health;
  const bar = (n, total) => {
    const w = 24;
    const filled = total ? Math.round((n / total) * w) : 0;
    return C.green('█'.repeat(filled)) + C.dim('░'.repeat(w - filled)) + ` ${n}/${total}`;
  };
  console.log(C.bold('\nLABS · здоровье экосистемы\n'));
  console.log(`  доступность репозиториев   ${bar(h.reachable, h.labs)}`);
  console.log(`  дословная копия стандарта  ${bar(h.withStandardsMirror, h.labs)}`);
  console.log(`  тесты                      ${bar(h.withTests, h.labs)}`);
  console.log(`  CI                         ${bar(h.withCi, h.labs)}`);
  console.log('');
  if (h.composition) {
    const c = h.composition;
    console.log(`  ${C.bold('состав')} ${c.active.join(' · ')}`);
    if (c.deferred.length) {
      console.log(`  ${C.dim(`отложены ${c.deferred.join(' · ')} — известны, но обязательств нет`)}`);
    }
    console.log('');
  }
  console.log(`  ${C.bold('готовность к агентам')}: ${(r.graph.labs || []).filter((l) => l.agentReady).length}/${h.labs}`);
  console.log(`  ${C.bold('паттерны с кодом')}: ${(r.graph.patterns || []).filter((p) => p.providers.length).length}/${(r.graph.patterns || []).length}`);
  if (h.reuse) {
    const q = h.reuse;
    const mark = q.packagesInstalled === 0 ? C.red : q.ratio >= 50 ? C.green : C.yellow;
    console.log(
      `  ${C.bold('переиспользование пакетов')}: ${mark(`${q.packagesInstalled}/${q.packagesClaimed}`)} ${C.dim('заявлено в реестре → подключено в package.json')}`
    );
  }
  console.log('');
  console.log(`  действий ${PRIO.P0} ${h.actions.P0}  ${PRIO.P1} ${h.actions.P1}  ${PRIO.P2} ${h.actions.P2}`);
  const findingsByCode = Object.entries(h.findingsByCode).sort((a, b) => b[1] - a[1]);
  if (findingsByCode.length) {
    console.log(`\n  ${C.bold('частые расхождения')}`);
    for (const [code, n] of findingsByCode.slice(0, 6)) console.log(`    ${String(n).padStart(2)} · ${code}`);
  }
  if (h.actions.P0) process.exitCode = 1;
}

function cmdUi() {
  const { errors, graph } = validate();
  if (errors.length) {
    console.error(C.red('Реестр невалиден — аудит стиля остановлен.'));
    for (const e of errors) console.error(`  ${TAG.error} ${e}`);
    process.exitCode = 1;
    return;
  }

  console.log(`\n${C.bold('LABS · стиль интерфейса')}\n`);
  console.log(`  ${C.dim('Статическая инвентаризация src/index.css ветки по умолчанию; компоновка не измеряется.')}`);

  let mirrorOk = true;
  for (const file of ['tokens.css', 'tailwind.css']) {
    const source = path.join(DIRS.standards, 'tokens', file);
    const mirror = path.join(ROOT, 'packages', 'labs-ui-tokens', file);
    const equal = fs.existsSync(source) && fs.existsSync(mirror)
      && fs.readFileSync(source).equals(fs.readFileSync(mirror));
    mirrorOk = mirrorOk && equal;
    console.log(`  токены ${file.padEnd(12)} ${equal ? C.green('совпадают со стандартом') : C.red('РАСХОЖДЕНИЕ')}`);
  }

  const active = graph.labs.filter((lab) => lab.active !== false);
  for (const result of auditStyles(active)) {
    if (!result.ok) {
      console.log(`  ${result.lab.padEnd(10)} ${C.yellow('нет данных')} · ${result.error}`);
      continue;
    }
    const themes = result.theme_data_attribute || result.theme_system_preference
      ? `${result.theme_data_attribute ? 'data-theme' : ''}${result.theme_data_attribute && result.theme_system_preference ? '+' : ''}${result.theme_system_preference ? 'prefers-color-scheme' : ''}`
      : 'не найдено';
    const offFonts = result.font_off_scale.length ? result.font_off_scale.join(', ') : 'нет';
    console.log(
      `  ${result.lab.padEnd(10)} ` +
      `токены ${String(result.token_refs).padStart(2)}${result.token_import ? ' + import' : ''} · ` +
      `цветовые литералы ${String(result.color_literals).padStart(2)} · ` +
      `темы ${themes} · ` +
      `радиусы ${result.nonzero_radius_rules} · ` +
      `кегли вне шкалы ${offFonts} · ` +
      `тени ${result.shadow_rules}`
    );
  }

  console.log(`\n  ${C.dim('Счётчики — подсказка по одной CSS-точке входа, не доказательство соответствия.')}`);
  console.log(`  ${C.dim('TSX, inline/runtime-стили, canvas и реальный вид страницы не проверяются.')}`);
  if (!mirrorOk) process.exitCode = 1;
}

// ---------------- entry ----------------
const [cmd, ...rest] = process.argv.slice(2);
switch (cmd) {
  case 'validate':
    cmdValidate();
    break;
  case 'doctor':
    cmdDoctor();
    break;
  case 'build':
    cmdBuild({ check: rest.includes('--check') });
    break;
  case 'new':
    cmdNew(rest);
    break;
  case 'serve':
    cmdServe();
    break;
  case 'contrast':
    cmdContrast();
    break;
  case 'ui':
    cmdUi();
    break;
  case 'audit':
    cmdAudit();
    break;
  case 'plan':
    cmdPlan({ write: rest.includes('--write') });
    break;
  case 'health':
    cmdHealth();
    break;
  case 'lean':
    cmdLean();
    break;
  case 'agents':
    cmdAgents({ check: rest.includes('--check') });
    break;
  case 'org':
    cmdOrg();
    break;
  case 'sync':
    cmdSync(rest);
    break;
  case 'run':
    cmdRun({ apply: rest.includes('--apply') });
    break;
  default:
    console.log(
      'Команды: validate | doctor | build [--check] | contrast | ui | audit | plan [--write] | health | lean | agents [--check] | org | sync --remote <snapshot> | run [--apply] | new lab <id> | new pattern <P-0000> <title> | serve'
    );
    process.exitCode = cmd ? 1 : 0;
}
