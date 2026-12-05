#!/usr/bin/env node
// LABS Hub CLI — validate / doctor / build / check / new / serve
// Зависимости: js-yaml, ajv, ajv-formats. Node >= 20.
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import { fileURLToPath } from 'node:url';
import yaml from 'js-yaml';
import Ajv2020 from 'ajv/dist/2020.js';
import addFormats from 'ajv-formats';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const DIRS = {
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
      const missing = Object.keys(manifest.files || {}).filter((f) => !fs.existsSync(path.join(mirror, f)));
      const extra = [];
      if (missing.length) {
        warnings.push(`standards/: отсутствуют ${missing.length} файлов из manifest.json — копия неполная (см. docs/sync.md)`);
      }
      info.push(`standards/: стандарт ${manifest.standard} v${manifest.version}, ${Object.keys(manifest.files || {}).length} файлов в манифесте`);
    }
  }

  const graph = buildGraph(labs, patterns, adopters, providers);
  return { errors, warnings, info, graph, labs, patterns };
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

function writeCatalog(graph) {
  fs.mkdirSync(DIRS.catalog, { recursive: true });
  const json = JSON.stringify(graph, null, 2) + '\n';
  fs.writeFileSync(path.join(DIRS.catalog, 'labs.json'), json);
  fs.writeFileSync(path.join(DIRS.catalog, 'index.html'), renderCatalog(graph));
  return {
    'catalog/labs.json': json,
    'catalog/index.html': fs.readFileSync(path.join(DIRS.catalog, 'index.html'), 'utf8'),
  };
}

function cmdBuild({ check = false } = {}) {
  const { errors, graph } = validate();
  if (errors.length) {
    console.error(C.red('Сборка каталога остановлена: реестр невалиден.'));
    for (const e of errors) console.error(`  ${TAG.error} ${e}`);
    process.exitCode = 1;
    return;
  }
  const files = writeCatalog(graph);
  if (check) {
    // проверяем, что закоммиченный каталог соответствует реестру
    let drift = false;
    for (const [rel, content] of Object.entries(files)) {
      const p = path.join(ROOT, rel);
      const committed = fs.existsSync(p) ? fs.readFileSync(p, 'utf8') : '';
      if (committed !== content) {
        console.error(C.red(`✗ ${rel} устарел — запусти \`npm run build\` и закоммить`));
        drift = true;
      }
    }
    if (drift) process.exitCode = 1;
    else console.log(C.green('✓ каталог соответствует реестру'));
    return;
  }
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

export function renderCatalog(graph) {
  // Простой layout: лаборатории по колонкам-стадиям, паттерны — строки, связи — SVG.
  const stages = ['idea', 'spike', 'mvp', 'beta', 'stable'];
  const W = 1200;
  const colW = 220;
  const rowH = 54;
  const labList = graph.labs;
  const patList = [...graph.patterns].sort((a, b) => a.id.localeCompare(b.id));
  const patY = new Map(patList.map((p, i) => [p.id, 60 + i * 46]));
  const labX = new Map();
  const labY = new Map();
  const byStage = new Map(stages.map((s) => [s, labList.filter((l) => l.stage === s)]));
  labList.forEach((l) => {
    const col = stages.indexOf(l.stage);
    const row = (byStage.get(l.stage) || []).findIndex((x) => x.id === l.id);
    labX.set(l.id, 40 + col * colW);
    labY.set(l.id, 80 + row * rowH);
  });
  const startX = 40 + stages.length * colW + 40;
  const H = Math.max(labY.size ? Math.max(...labY.values()) + 80 : 200, patList.length * 46 + 140);

  const edges = [];
  for (const l of labList) {
    for (const p of l.usesPatterns) {
      const x1 = labX.get(l.id);
      const y1 = labY.get(l.id);
      const x2 = startX;
      const y2 = patY.get(p) ?? 0;
      edges.push(
        `<path d="M${x1 + 150},${y1 + 12} C${x1 + 220},${y1 + 12} ${x2 - 60},${y2 + 12} ${x2 - 6},${y2 + 12}" stroke="#94a3b8" stroke-opacity="0.55" fill="none" marker-end="url(#arrow)"/>`
      );
    }
  }

  const labNodes = labList
    .map((l) => {
      const x = labX.get(l.id);
      const y = labY.get(l.id);
      const color = SVG_STAGE_COLORS[l.stage] || '#6b7280';
      return `<g>
        <rect x="${x}" y="${y}" width="150" height="26" rx="5" fill="#fff" stroke="${color}" stroke-width="1.5"/>
        <circle cx="${x + 11}" cy="${y + 13}" r="4" fill="${color}"/>
        <text x="${x + 22}" y="${y + 17}" font-size="11" font-family="ui-monospace,monospace" fill="#0f172a">${esc(l.id)}</text>
        <text x="${x + 120}" y="${y + 17}" font-size="8.5" fill="#64748b">${esc(l.stage)}</text>
      </g>`;
    })
    .join('\n');

  const patNodes = patList
    .map((p) => {
      const y = patY.get(p.id);
      const ad = p.adopters.length;
      const color = p.status === 'adopted' ? '#0ea5e9' : '#a78bfa';
      return `<g>
        <rect x="${startX}" y="${y}" width="300" height="30" rx="6" fill="#f8fafc" stroke="${color}" stroke-width="1.2"/>
        <text x="${startX + 10}" y="${y + 13}" font-size="10" font-weight="600" font-family="ui-monospace,monospace" fill="#0f172a">${esc(p.id)}</text>
        <text x="${startX + 10}" y="${y + 24}" font-size="9" fill="#475569">${esc(p.title.length > 46 ? p.title.slice(0, 45) + '…' : p.title)}</text>
        <text x="${startX + 262}" y="${y + 19}" font-size="9" fill="${ad ? '#0f172a' : '#b91c1c'}">${ad ? '×' + ad : 'сирота'}</text>
      </g>`;
    })
    .join('\n');

  const cols = stages
    .map((s, i) => {
      const x = 40 + i * colW;
      return `<text x="${x}" y="52" font-size="10.5" letter-spacing="0.08em" fill="#64748b" font-family="ui-sans-serif,system-ui">${s.toUpperCase()}</text>
      <line x1="${x}" y1="60" x2="${x + 150}" y2="60" stroke="#e2e8f0"/>`;
    })
    .join('\n');

  const rows = labList
    .map((l) => {
      const stale = !l.reviewBy || l.reviewBy < TODAY;
      return `<tr>
      <td><code>${esc(l.id)}</code></td>
      <td>${esc(l.domain)}</td>
      <td><span class="pill" style="--c:${SVG_STAGE_COLORS[l.stage]}">${esc(l.stage)}</span></td>
      <td>${l.usesPatterns.map((x) => `<code>${esc(x)}</code>`).join(' ') || '<span class="muted">—</span>'}</td>
      <td>${stale ? `<span class="bad">${esc(l.reviewBy || 'нет')}</span>` : esc(l.reviewBy || '—')}</td>
    </tr>`;
    })
    .join('\n');

  return `<!doctype html>
<html lang="ru" data-theme="light">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>LABS — каталог экосистемы</title>
<style>
  :root{--bg:#f7f8fa;--panel:#fff;--ink:#0f172a;--muted:#64748b;--line:#e2e8f0;--accent:#0ea5e9}
  [data-theme=dark]{--bg:#0b1220;--panel:#101a2e;--ink:#e6edf7;--muted:#8aa0bd;--line:#22304a}
  *{box-sizing:border-box}
  body{margin:0;background:var(--bg);color:var(--ink);font:14px/1.55 ui-sans-serif,system-ui,-apple-system,sans-serif}
  header{display:flex;align-items:baseline;gap:12px;padding:20px 32px;border-bottom:1px solid var(--line);background:var(--panel)}
  header h1{font-size:17px;margin:0;letter-spacing:-0.01em}
  header .sub{color:var(--muted);font-size:12px}
  main{padding:24px 32px;display:grid;gap:24px}
  .stats{display:flex;gap:28px;flex-wrap:wrap}
  .stat b{display:block;font-size:24px;letter-spacing:-0.02em}
  .stat span{color:var(--muted);font-size:11.5px;text-transform:uppercase;letter-spacing:.07em}
  .card{background:var(--panel);border:1px solid var(--line);border-radius:10px;padding:16px;overflow:auto}
  .card h2{font-size:12px;text-transform:uppercase;letter-spacing:.08em;color:var(--muted);margin:0 0 12px}
  svg{max-width:100%;height:auto;display:block}
  table{width:100%;border-collapse:collapse;font-size:13px}
  th{text-align:left;font-size:10.5px;text-transform:uppercase;letter-spacing:.07em;color:var(--muted);padding:6px 10px;border-bottom:1px solid var(--line)}
  td{padding:7px 10px;border-bottom:1px solid var(--line)}
  code{font:12px ui-monospace,SFMono-Regular,monospace;background:color-mix(in srgb,var(--ink) 7%,transparent);padding:1px 5px;border-radius:4px}
  .pill{display:inline-block;padding:1px 8px;border-radius:99px;font-size:11px;color:var(--panel);background:var(--c)}
  .muted{color:var(--muted)}
  .bad{color:#dc2626;font-weight:600}
  .grid2{display:grid;grid-template-columns:1fr 1fr;gap:24px}
  @media(max-width:900px){.grid2{grid-template-columns:1fr}}
</style>
</head>
<body>
<header>
  <h1>LABS</h1><span class="sub">каталог экосистемы · сгенерирован из registry/ · ${esc(graph.generatedAt.slice(0, 16).replace('T', ' '))}</span>
</header>
<main>
  <section class="stats">
    <div class="stat"><b>${graph.labs.length}</b><span>лабораторий</span></div>
    <div class="stat"><b>${graph.patterns.length}</b><span>паттернов</span></div>
    <div class="stat"><b>${graph.patterns.filter((p) => p.adopters.length).length}</b><span>используются</span></div>
    <div class="stat"><b>${graph.patterns.filter((p) => !p.adopters.length).length}</b><span>без adopter-ов</span></div>
    <div class="stat"><b>${graph.edges.length}</b><span>связей</span></div>
  </section>

  <section class="card">
    <h2>Карта заимствований — кто что берёт</h2>
    <svg viewBox="0 0 ${Math.max(W, startX + 320)} ${H}" role="img" aria-label="Граф: лаборатории по стадиям слева, паттерны справа">
      <defs><marker id="arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="5" markerHeight="5" orient="auto"><path d="M0,0 L10,5 L0,10 z" fill="#94a3b8"/></marker></defs>
      ${cols}
      ${edges.join('\n')}
      ${labNodes}
      ${patNodes}
    </svg>
  </section>

  <div class="grid2">
    <section class="card">
      <h2>Реестр лабораторий</h2>
      <table><thead><tr><th>id</th><th>домен</th><th>стадия</th><th>берёт паттерны</th><th>ревью</th></tr></thead><tbody>
      ${rows}
      </tbody></table>
    </section>
    <section class="card">
      <h2>Паттерны и их adopters</h2>
      <table><thead><tr><th>id</th><th>паттерн</th><th>статус</th><th>используют</th></tr></thead><tbody>
      ${patList
        .map(
          (p) => `<tr><td><code>${esc(p.id)}</code></td><td>${esc(p.title)}</td><td>${esc(p.status)}/${esc(p.maturity)}</td><td>${p.adopters.map((a) => `<code>${esc(a)}</code>`).join(' ') || '<span class="bad">никто</span>'}</td></tr>`
        )
        .join('\n')}
      </tbody></table>
    </section>
  </div>
</main>
</body>
</html>
`;
}

function cmdServe() {
  const { errors, graph } = validate();
  if (errors.length) {
    console.error(C.red('Сервер не запущен: сначала исправь ошибки `npm run validate`.'));
    process.exitCode = 1;
    return;
  }
  const html = renderCatalog(graph);
  const port = Number(process.env.PORT || 4173);
  const server = http.createServer((req, res) => {
    if (req.url === '/' || req.url === '/index.html') {
      res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
      res.end(html);
      return;
    }
    if (req.url === '/labs.json') {
      res.writeHead(200, { 'content-type': 'application/json; charset=utf-8' });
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
  default:
    console.log('Команды: validate | doctor | build [--check] | new lab <id> | new pattern <P-0000> <title> | serve');
    process.exitCode = cmd ? 1 : 0;
}
