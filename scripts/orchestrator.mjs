/**
 * Оркестратор экосистемы LABS.
 *
 * Хаб не просто описывает экосистему — он её ведёт:
 *   1. АУДИТ     — сверяет реестр с фактическим состоянием репозиториев (GitHub API).
 *   2. ДРЕЙФ     — находит расхождения: стандарт не скопирован, паттерн заявлен, но не применён.
 *   3. РЕШЕНИЯ   — предлагает действия с приоритетом и обоснованием, а не «список TODO».
 *   4. ПЛАН      — выдаёт машиночитаемый план, который может выполнить человек или агент.
 *
 * Принцип: оркестратор НЕ меняет чужие репозитории сам. Он готовит решение,
 * владелец подтверждает, и только тогда действие исполняется. Это H-7.
 */
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const GH_TIMEOUT = 12000;

/** Безопасный вызов gh. Возвращает {ok, data} либо {ok:false, error}. */
export function gh(args, { timeout = GH_TIMEOUT } = {}) {
  try {
    const out = execFileSync('gh', args, {
      encoding: 'utf8',
      timeout,
      stdio: ['ignore', 'pipe', 'pipe'],
      env: { ...process.env, GH_PAGER: '', NO_COLOR: '1' },
    });
    return { ok: true, data: out.trim() };
  } catch (e) {
    return { ok: false, error: (e.stderr || e.message || 'gh failed').toString().trim().slice(0, 300) };
  }
}

export function ghJson(args) {
  const r = gh(args);
  if (!r.ok) return { ok: false, error: r.error };
  try {
    return { ok: true, data: JSON.parse(r.data) };
  } catch (e) {
    return { ok: false, error: `не JSON: ${e.message}` };
  }
}

/** Проверка доступности GitHub без сетевого шума. */
export function ghAvailable() {
  const r = ghJson(['api', 'rate_limit']);
  if (!r.ok) return { available: false, error: r.error };
  return {
    available: true,
    remaining: r.data.rate?.remaining ?? null,
    limit: r.data.rate?.limit ?? null,
  };
}

/** Разбор ссылки https://github.com/OWNER/REPO -> {owner, repo}. */
export function parseRepoUrl(url = '') {
  const m = String(url).match(/github\.com[/:]([^/]+)\/([^/#?]+)/i);
  if (!m) return null;
  return { owner: m[1], repo: m[2].replace(/\.git$/, '') };
}

/**
 * Аудит одной лаборатории по фактам из GitHub.
 * Ничего не меняет: только читает.
 */
/** Пиктографические символы: иконка или маркер статуса в UI. ICON-01 их запрещает. */
const EMOJI_RE = /[\u{1F300}-\u{1FAFF}\u{2600}-\u{27BF}\u{2B00}-\u{2BFF}\u{FE0F}]/gu;

/** Число blob'ов в дереве ветки; null, если ветку не удалось прочитать. */
function treeFileCount(ref, branch) {
  const t = ghJson(['api', `repos/${ref.owner}/${ref.repo}/git/trees/${branch}?recursive=1`]);
  if (!t.ok || !Array.isArray(t.data?.tree)) return null;
  return t.data.tree.filter((n) => n.type === 'blob').length;
}


/**
 * Состав экосистемы отделён от знания о ней.
 *
 * Владелец ведёт состав сам. Пока состав — parts, fx, organ; archon, cinematic
 * и mat известны, но отложены: за ними не наблюдают и соответствия не требуют.
 *
 * Разделение важно потому, что у отложенных есть зависимости: mat — единственный
 * поставщик labs-rng, labs-visual и P-0002. Если бы «убрать из состава» означало
 * «забыть»، активные лаборатории остались бы без общего пакета.
 *
 * Поэтому: active определяет ОБЯЗАТЕЛЬСТВА, а не существование.
 */
export const COMPLIANCE = {
  active: 'обязан соответствовать стандарту: дрейф — дефект, его видно в отчёте',
  inactive: 'известен, но вне состава: дрейф — сведения, не дефект',
};

/** Обязан ли хаб требовать соответствия от лаборатории. По умолчанию — да. */
export function mustComply(lab) {
  return lab?.active !== false;
}

/**
 * Переопределение уровня находки для отложенных лабораторий.
 * Отложенная не хуже активной — она просто не в текущем составе.
 */
export function levelFor(lab, level) {
  if (mustComply(lab)) return level;
  return level === 'error' ? 'warn' : 'info';
}

/** Группировка аудита: сначала то, за что отвечаем, потом остальное. */
export function splitByComposition(audit = []) {
  const active = [];
  const deferred = [];
  for (const a of audit) (mustComply({ active: a.active }) ? active : deferred).push(a);
  return { active, deferred };
}

export function auditLab(lab, { mirrorManifest } = {}) {
  const ref = parseRepoUrl(lab.repo);
  const facts = {
    id: lab.id,
    repo: lab.repo,
    // Состав ведёт владелец: отложенная лаборатория известна, но не входит
    // в текущую экосистему — обязательств соответствия с неё нет.
    active: lab.active !== false,
    reachable: false,
    defaultBranch: null,
    hasSharedMirror: false,
    hasLabManifest: false,
    hasTests: false,
    hasCi: false,
    scripts: [],
    deps: [],
    frameworks: [],
    license: null,
    lastCommit: null,
    staleDays: null,
    findings: [],
    error: null,
  };

  if (!ref) {
    facts.findings.push({ level: 'error', code: 'NO_REPO', text: 'в реестре нет ссылки на репозиторий' });
    return facts;
  }

  const meta = ghJson(['api', `repos/${ref.owner}/${ref.repo}`]);
  if (!meta.ok) {
    facts.error = meta.error;
    facts.findings.push({ level: 'error', code: 'UNREACHABLE', text: `репозиторий недоступен: ${meta.error}` });
    return facts;
  }
  facts.reachable = true;
  facts.license = meta.data.license?.spdx_id ?? null;
  facts.lastCommit = meta.data.pushed_at;

  // --- на какой ветке вообще живёт работа -------------------------------
  // Лаборатории (как и хаб) работают на `arena/*`, а `main` нередко остаётся
  // заглушкой «Init». Аудит только по default branch объявляет живые тесты
  // отсутствующими — это ложное обвинение, худший вид дрейфа. Поэтому
  // сравниваем деревья и меряем самую развитую ветку, отдельно отмечая разрыв.
  facts.defaultBranch = meta.data.default_branch;
  let branchToAudit = facts.defaultBranch;
  const branches = ghJson(['api', `repos/${ref.owner}/${ref.repo}/branches?per_page=100`]);
  if (branches.ok && Array.isArray(branches.data)) {
    const list = branches.data.filter((b) => b && b.name);
    const base = list.find((b) => b.name === facts.defaultBranch);
    const baseCount = base ? (treeFileCount(ref, base.name) ?? 0) : 0;

    // Самой развитой считаем ветку с наибольшим числом файлов в дереве;
    // при равенстве приоритет у уже выбранной, чтобы результат был стабилен.
    let best = { name: facts.defaultBranch, count: baseCount };
    for (const b of list) {
      if (b.name === facts.defaultBranch) continue;
      const c = treeFileCount(ref, b.name);
      if (c !== null && c > best.count) best = { name: b.name, count: c };
    }

    facts.branches = list.map((b) => b.name);
    facts.branchFileCounts = { [facts.defaultBranch]: baseCount };
    if (best.name !== facts.defaultBranch) {
      facts.auditedBranch = best.name;
      facts.branchFileCounts[best.name] = best.count;
      branchToAudit = best.name;
      const gap = best.count - baseCount;
      // Разрыв — это состояние экосистемы, а не ошибка кода. Уровень warn:
      // ветка не влита, значит достижения лаборатории невидимы снаружи.
      if (gap > 0) {
        facts.findings.push({
          level: 'warn',
          code: 'WORK_NOT_MERGED',
          text: `работа на ${best.name} (${best.count} файлов), ${facts.defaultBranch} — ${baseCount}: достижения не влиты и не видны потребителям`,
        });
      }
    }
  }

  const root = ghJson(['api', `repos/${ref.owner}/${ref.repo}/contents?ref=${branchToAudit}`]);
  if (root.ok && Array.isArray(root.data)) {
    const names = new Set(root.data.map((x) => x.name));
    const dirs = new Set(root.data.filter((x) => x.type === 'dir').map((x) => x.name));
    facts.hasSharedMirror = dirs.has('shared') || dirs.has('standards');
    facts.hasLabManifest = names.has('lab.yaml') || names.has('lab.json');
    facts.hasCi = dirs.has('.github');
    // Тесты лежат по-разному: папкой (tests/), рядом с кодом (src/**/*.test.ts)
    // или вовсе отсутствуют. Проверять только наличие каталога — значит
    // объявить archon «без тестов», хотя у него 30+ файлов *.test.ts.
    facts.hasTestDir = dirs.has('tests') || dirs.has('test') || dirs.has('e2e');
    facts.hasTests = facts.hasTestDir;

    // Дословная копия стандарта: ищем в shared/ и standards/ файлы из манифеста.
    if (facts.hasSharedMirror && mirrorManifest?.files) {
      const probe = ['shared/manifest.json', 'standards/manifest.json'];
      for (const path of probe) {
        const m = ghJson(['api', `repos/${ref.owner}/${ref.repo}/contents/${path}?ref=${branchToAudit}`]);
        if (m.ok) {
          try {
            const content = JSON.parse(Buffer.from(m.data.content, 'base64').toString('utf8'));
            if (content.version) facts.mirrorVersion = content.version;
          } catch {
            /* повреждённый манифест — уже находка */
            facts.findings.push({ level: 'warn', code: 'BAD_MIRROR_MANIFEST', text: `${path} не читается` });
          }
          break;
        }
      }
    }
  }

  const pkg = ghJson(['api', `repos/${ref.owner}/${ref.repo}/contents/package.json?ref=${branchToAudit}`]);
  if (pkg.ok) {
    try {
      const p = JSON.parse(Buffer.from(pkg.data.content, 'base64').toString('utf8'));
      facts.scripts = Object.keys(p.scripts || {});
      facts.deps = Object.keys({ ...p.dependencies, ...p.devDependencies }).sort();
      facts.packageName = p.name || null;
      // Имя шаблона = проект не переименован. Такой пакет нельзя ни
      // опубликовать как labs-*, ни отличить от соседа в зависимостях.
      if (facts.packageName && !/^labs[-.]/.test(facts.packageName) && !/^[a-z0-9][a-z0-9-]*\.lab$/.test(facts.packageName)) {
        facts.findings.push({
          level: 'info',
          code: 'TEMPLATE_NAME',
          text: `имя пакета \`${facts.packageName}\` не переименовано: это имя шаблона, а не проекта`,
        });
      }
    } catch {
      facts.findings.push({ level: 'warn', code: 'BAD_PACKAGE', text: 'package.json не разбирается' });
    }
  }

  // Стек по фактическим зависимостям, а не по декларации в реестре.
  const d = new Set(facts.deps);
  if (d.has('react')) facts.frameworks.push('react');
  if (d.has('next')) facts.frameworks.push('next');
  if (d.has('vite')) facts.frameworks.push('vite');
  if (d.has('three')) facts.frameworks.push('three');
  if (d.has('typescript')) facts.frameworks.push('typescript');
  if (d.has('vitest') || d.has('jest')) facts.frameworks.push('tests');

  // --- глубокий аудит кода: заявленный паттерн против факта (P-0004) ---
  // Ищем текстом по дереву: Math.random — запрещён, детерминированный генератор — обязателен.
  if (!facts.codeAudit) {
    const tree = ghJson(['api', `repos/${ref.owner}/${ref.repo}/git/trees/${branchToAudit}?recursive=1`]);
    if (tree.ok && Array.isArray(tree.data.tree)) {
      const allBlobs = tree.data.tree.filter((n) => n.type === 'blob');
      const specCount = allBlobs.filter((n) => /(^|\/)(tests?|e2e)\/|\.(test|spec)\.[a-z]+$/.test(n.path)).length;
      facts.testFiles = specCount;
      if (specCount > 0) facts.hasTests = true;
      const code = allBlobs.filter((n) => /\.(ts|tsx|js|jsx|mjs)$/.test(n.path) && !n.path.includes('node_modules'));
      facts.codeFiles = code.length;
      facts.det = { mulberry32: 0, mathRandomFiles: 0, mathRandomCalls: 0 };
      facts.ui = { uiFiles: 0, labTokenFiles: 0, hardcodedHex: 0, scanned: 0, emoji: 0 };
      // ICON-01: набор иконок и эмодзи — правило хаба, обязательное для всех.
      facts.icons = { lucide: 0, emoji: 0 };
      // Ограничиваем число запросов: смотрим до 40 файлов, приоритет — исходники.
      for (const f of code.slice(0, 40)) {
        const blob = ghJson(['api', `repos/${ref.owner}/${ref.repo}/contents/${f.path}?ref=${branchToAudit}`]);
        if (!blob.ok) continue;
        let text = '';
        try {
          text = Buffer.from(blob.data.content, 'base64').toString('utf8');
        } catch {
          continue;
        }
        if (/function\s+mulberry32|seedrandom|xorshift|splitmix|sfc32/.test(text)) facts.det.mulberry32 += 1;
        const calls = (text.match(/Math\.random\(\)/g) || []).length;
        if (calls) {
          facts.det.mathRandomFiles += 1;
          facts.det.mathRandomCalls += calls;
        }
        // UI-01: стили должны идти через токены --lab-*, а не через разовые цвета.
        if (/\.(tsx|jsx)$/.test(f.path)) {
          facts.ui.scanned += 1;
          if (/style=\{\{|className=/.test(text)) facts.ui.uiFiles += 1;
          if (/--lab-|lab-color|tokens\.css/.test(text)) facts.ui.labTokenFiles += 1;
          const hexes = (text.match(/#[0-9a-fA-F]{3,8}\b/g) || []).length;
          if (hexes > 3) facts.ui.hardcodedHex += 1;
          // ICON-01: эмодзи в JSX — это иконка или маркер статуса в интерфейсе.
          const em = (text.match(EMOJI_RE) || []).length;
          if (em) { facts.icons.emoji += em; facts.ui.emoji += em; }
        }
        if (/\.(css|scss)$/.test(f.path)) {
          const em = (text.match(EMOJI_RE) || []).length;
          if (em) { facts.icons.emoji += em; facts.ui.emoji += em; }
        }
        if (/lucide/.test(text)) facts.icons.lucide += 1;
      }
    }
  }

  // --- правила дрейфа ---
  // Уровни собираются с учётом состава: у отложенной лаборатории дефект
  // остаётся сведением, а не обвинением. Приведение — в конце аудита.
  if (!facts.hasSharedMirror) {
    facts.findings.push({
      level: 'warn',
      code: 'NO_STANDARDS_MIRROR',
      text: 'нет дословной копии стандарта (shared/ или standards/) — PR-14 не выполнен',
    });
  } else if (mirrorManifest?.version && facts.mirrorVersion && facts.mirrorVersion !== mirrorManifest.version) {
    facts.findings.push({
      level: 'warn',
      code: 'STALE_MIRROR',
      text: `копия стандарта v${facts.mirrorVersion}, хаб на v${mirrorManifest.version}`,
    });
  }
  // ICON-01: правило хаба, действует на всю экосистему, а не только на каталог.
  if (facts.icons?.emoji > 0) {
    facts.findings.push({
      level: 'warn',
      code: 'EMOJI_AS_ICON',
      text: `${facts.icons.emoji} эмодзи в UI-файлах — иконки заменяются на lucide (ICON-01)`,
    });
  }
  if (facts.icons?.lucide > 0) {
    facts.findings.push({ level: 'info', code: 'LUCIDE_PRESENT', text: `lucide уже используется в ${facts.icons.lucide} файлах` });
  }

  if (!facts.hasTests) {
    // Каталог без скрипта — тоже проблема, но другая: тесты не запускаются.
    facts.findings.push({
      level: 'warn',
      code: 'NO_TESTS',
      text: facts.scripts?.includes('test') ? 'скрипт test есть, но файлов тестов не найдено' : 'тестов нет: ни каталога, ни *.test.*',
    });
  }
  if (!facts.scripts.includes('test')) {
    facts.findings.push({ level: 'warn', code: 'NO_TEST_SCRIPT', text: 'в package.json нет скрипта test' });
  }
  if (!facts.hasCi) {
    facts.findings.push({ level: 'warn', code: 'NO_CI', text: 'нет .github — проверки не автоматизированы' });
  }
  if (facts.license !== 'MIT') {
    facts.findings.push({ level: 'warn', code: 'LICENSE_MISMATCH', text: `лицензия ${facts.license ?? 'не определена'}, в LABS — MIT` });
  }
  if (facts.lastCommit) {
    const days = Math.floor((Date.now() - new Date(facts.lastCommit)) / 86400000);
    facts.staleDays = days;
    if (days > 30) facts.findings.push({ level: 'info', code: 'QUIET', text: `последний коммит ${days} дн. назад` });
  }

  if (facts.det) {
    if (facts.det.mathRandomCalls > 0) {
      // Уровень зависит от того, заявлен ли P-0004. Стандарт LABS 0.5.1 Math.random
      // не запрещает — это требование нашего паттерна, поэтому:
      // заявлен детерминизм → обвинение ложное (error); не заявлен → совет (info).
      const claimsDeterminism = (lab.usesPatterns || []).includes('P-0004');
      facts.findings.push({
        level: claimsDeterminism ? 'error' : 'info',
        code: claimsDeterminism ? 'NONDETERMINISTIC_CODE' : 'MATH_RANDOM_ADVISORY',
        text: claimsDeterminism
          ? `Math.random() — ${facts.det.mathRandomCalls} вызовов в ${facts.det.mathRandomFiles} файлах при заявленном P-0004: заявка не подтверждается`
          : `Math.random() — ${facts.det.mathRandomCalls} вызовов в ${facts.det.mathRandomFiles} файлах: воспроизводимость недостижима (P-0004 не заявлен)`,
      });
    }
    if (facts.det.mulberry32 > 0) {
      facts.findings.push({
        level: 'info',
        code: 'RNG_PRESENT',
        text: `детерминированный генератор найден в ${facts.det.mulberry32} файл(ах)`,
      });
    }
  }

  // UI-01 / UI-03: есть UI, но стили не на токенах LABS — интерфейс не будет единым.
  if (facts.ui && facts.ui.uiFiles > 0 && facts.ui.labTokenFiles === 0) {
    facts.findings.push({
      level: 'warn',
      code: 'NO_LAB_TOKENS',
      text: `UI есть (${facts.ui.uiFiles} файл(ов)), но токены LABS не используются — единый язык нарушен (UI-01)`,
    });
  }
  if (facts.ui && facts.ui.hardcodedHex >= 2) {
    facts.findings.push({
      level: 'warn',
      code: 'HARDCODED_COLORS',
      text: `разовые цвета в ${facts.ui.hardcodedHex} UI-файлах — нарушение UI-01`,
    });
  }

  // Декларация против факта: если реестр говорит agent_ready, а агентных интерфейсов нет.
  if (lab.agentReady && !facts.hasLabManifest) {
    facts.findings.push({
      level: 'warn',
      code: 'AGENT_CLAIM_UNBACKED',
      text: 'заявлено «готов к агентам», но в репозитории нет lab.yaml',
    });
  }

  // Заявка на общий пакет против факта подключения.
  // uses.packages говорит «беру отсюда», package.json говорит, что взято.
  // Пока это не сравнивается, фраза «15 общих пакетов» остаётся намерением:
  // сейчас в экосистеме 15 заявок и 0 импортов.
  const claimed = Array.isArray(lab.usesPackages) ? lab.usesPackages : [];
  const installed = new Set(facts.deps || []);
  facts.packages = {
    claimed,
    installed: claimed.filter((p) => installed.has(p)),
    unbacked: claimed.filter((p) => !installed.has(p)),
  };
  if (facts.packages.unbacked.length) {
    facts.findings.push({
      level: 'warn',
      code: 'USES_UNBACKED',
      text: `заявлено использование пакетов без подключения: ${facts.packages.unbacked.join(', ')} — в package.json их нет`,
    });
  }

  // Пакет без версии нельзя ни улучшать, ни сверять: копии разойдутся незаметно.
  // FOUNDATION.md называет версионирование копий открытым решением — а без него
  // «постоянно улучшать» означает «постоянно ломать чужое».
  if (facts.packages.installed.length) {
    const unversioned = facts.packages.installed.filter((p) => !facts.packageVersions?.[p]);
    if (unversioned.length) {
      facts.findings.push({
        level: 'info',
        code: 'PACKAGE_UNVERSIONED',
        text: `пакеты подключены без явной версии: ${unversioned.join(', ')} — копию нельзя сверить с оригиналом`,
      });
    }
  }

  // Состав: отложенная лаборатория не обязана соответствовать стандарту.
  // Её дефекты остаются в отчёте как сведения — чтобы не потерять знание,
  // но не считаются провалом экосистемы.
  if (!facts.active) {
    facts.findings = facts.findings.map((f) => ({
      ...f,
      level: f.level === 'error' ? 'warn' : 'info',
      deferred: true,
    }));
  }

  return facts;
}

/**
 * Сверяет заявленные `provides.packages` с реальным репозиторием.
 *
 * Зачем: агент, которому дали ссылку на хаб, должен знать, что можно взять
 * на самом деле, а не что заявлено. Имя пакета, которого нет в репозитории, —
 * это не «можно взять», это обещание.
 *
 * Проверяем три места, где пакет обычно живёт:
 *   packages/<name>/package.json · src/<name> · <name>/package.json
 * Один вызов API на репозиторий: content дерева корня и packages/, если есть.
 */

/**
 * Статические сигналы стиля по CSS entrypoint.
 * Это инвентаризация, не проверка соответствия: JSX, inline/runtime-стили и
 * реальные цвета canvas сюда не попадают. Компоновка намеренно не измеряется.
 */
export function styleOf(css) {
  if (typeof css !== 'string' || !css.trim()) return null;

  const tokenRefs = [...new Set(
    [...css.matchAll(/var\(\s*(--lab-[a-z0-9-]+)/gi)].map((m) => m[1])
  )];
  const hexColors = (css.match(/#[0-9a-f]{3,8}\b/gi) || []).length;
  const functionalColors = (css.match(/\b(?:rgba?|hsla?)\s*\(/gi) || []).length;
  const radiusValues = [...css.matchAll(/border-radius\s*:\s*([^;]+);/gi)]
    .map((m) => m[1].trim())
    .filter((value) => !/^0(?:px|rem|em|%)?$/i.test(value) && !/^var\(\s*--lab-/i.test(value));
  const fontSizes = [...new Set(
    [...css.matchAll(/font-size\s*:\s*([\d.]+)(px|rem|em)\b/gi)]
      .map((m) => `${m[1]}${m[2].toLowerCase()}`)
  )];
  const fontOffScale = fontSizes.filter((size) => {
    const m = size.match(/^([\d.]+)(px|rem|em)$/);
    if (!m) return true;
    const n = Number(m[1]);
    // px values can be compared directly; rem uses the conventional 16px base.
    const px = m[2] === 'rem' ? n * 16 : m[2] === 'px' ? n : null;
    return px === null || ![10, 11, 12, 13, 16].includes(px);
  });
  const themeData = /data-theme/.test(css);
  const themeSystem = /prefers-color-scheme/.test(css);
  const tokenImport = /@import[^;]*(?:labs-ui-tokens|standards\/tokens)/i.test(css);
  const shadowRules = [...css.matchAll(/(?:box|text)-shadow\s*:\s*([^;]+);/gi)]
    .filter((m) => m[1].trim().toLowerCase() !== 'none').length;

  return {
    token_refs: tokenRefs.length,
    token_names: tokenRefs,
    token_import: tokenImport,
    color_literals: hexColors + functionalColors,
    theme_data_attribute: themeData,
    theme_system_preference: themeSystem,
    nonzero_radius_rules: radiusValues.length,
    font_sizes: fontSizes,
    font_off_scale: fontOffScale,
    shadow_rules: shadowRules,
  };
}

/**
 * Считывает только `src/index.css` ветки по умолчанию активных лабораторий
 * (GitHub Contents API без ref). Внешние репозитории — read-only; недоступность
 * файла не выдаётся за ноль.
 */
export function auditStyles(labs) {
  return labs.map((lab) => {
    const ref = parseRepoUrl(lab.repo || '');
    if (!ref) return { lab: lab.id, path: 'src/index.css', ok: false, error: 'нет ссылки на GitHub' };

    const result = ghJson(['api', `repos/${ref.owner}/${ref.repo}/contents/src/index.css`]);
    if (!result.ok || !result.data?.content) {
      return {
        lab: lab.id,
        path: 'src/index.css',
        ok: false,
        error: result.error || 'файл недоступен или не содержит base64',
      };
    }

    let css;
    try {
      css = Buffer.from(result.data.content, 'base64').toString('utf8');
    } catch {
      return { lab: lab.id, path: 'src/index.css', ok: false, error: 'не удалось прочитать файл' };
    }
    return { lab: lab.id, path: 'src/index.css', ok: true, ...styleOf(css) };
  });
}

export function verifyProvides(labs, { snapshot = null, root = null } = {}) {
  const out = [];
  // Пакет может жить в самом хабе, а не в лаборатории: пока его никто
  // не забрал, это единственное место, где он существует и проверяется.
  const local = root ? localPackages(root) : [];
  for (const lab of labs) {
    const pkg = (lab.providesPackages || []).slice();
    if (!pkg.length) continue;
    const ref = parseRepoUrl(lab.repo || '');
    if (!ref) {
      out.push({
        lab: lab.id,
        manifest: null,
        packages: pkg.map((name) => ({ name, verified: false, reason: 'нет ссылки на репозиторий' }))
      });
      continue;
    }

    // Каждый запрос — в своём try и со своим результатом. 404 на packages/
    // не должен обнулять корень: иначе манифест «не найден» и проверка врёт.
    let root = [];
    let packagesDir = [];
    let manifest = null;

    if (snapshot?.root) root = snapshot.root;
    else {
      const r = ghJson(['api', `repos/${ref.owner}/${ref.repo}/contents`]);
      root = r?.ok ? (r.data || []).map((x) => x.name) : [];
    }

    if (root.includes('packages')) {
      const pr = ghJson(['api', `repos/${ref.owner}/${ref.repo}/contents/packages`]);
      packagesDir = pr?.ok ? (pr.data || []).map((x) => x.name) : [];
    }

    // Манифест — источник истины для подключённого пакета: папки может не быть,
    // а зависимость работать. Без него проверка врала бы в другую сторону.
    if (root.includes('package.json')) {
      const mr = ghJson(['api', `repos/${ref.owner}/${ref.repo}/contents/package.json`]);
      if (mr?.ok && mr.data?.content) {
        try {
          manifest = JSON.parse(Buffer.from(mr.data.content, 'base64').toString('utf8'));
        } catch {
          manifest = null;
        }
      }
    }

    const deps = {
      ...(manifest?.dependencies || {}),
      ...(manifest?.devDependencies || {}),
      ...(manifest?.peerDependencies || {})
    };
    const workspaces = Array.isArray(manifest?.workspaces)
      ? manifest.workspaces
      : Array.isArray(manifest?.workspaces?.packages)
        ? manifest.workspaces.packages
        : [];

    out.push({
      lab: lab.id,
      // Манифест нужен и сам по себе: имя пакета = имя шаблона означает,
      // что проект не переименован, и его нельзя опубликовать как labs-*.
      manifest: manifest
        ? { name: manifest.name || null, workspaces, deps: Object.keys(deps) }
        : null,
      packages: pkg.map((name) => {
        const inPackages = packagesDir.includes(name);
        const asDir = root.includes(name);
        const asDep = Object.prototype.hasOwnProperty.call(deps, name);
        // workspace: packages/* тоже даёт пакет, даже без записи в deps.
        const asWorkspace = workspaces.some((w) => {
          const clean = String(w).replace(/\/\*+$/, '');
          return clean === 'packages' && inPackages;
        });
        const inHub = local.some((lp) => lp.name === name);
        const found = inPackages || asDir || asDep || asWorkspace || inHub;
        // Точность важнее: агент должен знать, чем именно подтверждено.
        const how = inHub
          ? 'пакет хаба packages/'
          : inPackages
            ? 'папка packages/'
            : asDep
              ? 'зависимость в package.json'
              : asWorkspace
                ? 'workspace'
                : asDir
                  ? 'папка в корне'
                  : null;
        return {
          name,
          verified: found,
          path: inHub
            ? `packages/${name}`
            : inPackages
              ? `packages/${name}`
              : asDir
                ? name
                : asDep
                  ? 'package.json'
                  : null,
          how,
          reason: found ? `подтверждено: ${how}` : 'заявлено, но в репозитории нет'
        };
      })
    });
  }
  return out;
}

/**
 * Локальные пакеты хаба: `packages/<name>/package.json`.
 *
 * Хаб — не только реестр, но и место, где общий пакет может жить, пока
 * ни одна лаборатория его не забрала. Так заявка `labs-rng` перестаёт
 * быть текстом: у неё появляется реализация и тесты.
 */
export function localPackages(root) {
  const dir = path.join(root, 'packages');
  if (!fs.existsSync(dir)) return [];
  const out = [];
  for (const name of fs.readdirSync(dir)) {
    const manifest = path.join(dir, name, 'package.json');
    if (!fs.existsSync(manifest)) continue;
    try {
      const pkg = JSON.parse(fs.readFileSync(manifest, 'utf8'));
      out.push({
        name: pkg.name || name,
        version: pkg.version || null,
        dir: `packages/${name}`,
        deps: Object.keys(pkg.dependencies || {}),
        origin: pkg.labs?.origin || null,
        pattern: pkg.labs?.pattern || null,
        provider: 'hub',
        // Пакет — предложение, а не только код. Поля описывают, зачем он
        // и когда его НЕ надо брать: без этого «бери» — не совет, а реклама.
        offer: {
          problem: pkg.labs?.problem || null,
          does: pkg.labs?.does || null,
          take_when: pkg.labs?.take_when || null,
          dont_take_when: pkg.labs?.dont_take_when || null
        }
      });
    } catch {
      out.push({
        name, version: null, dir: `packages/${name}`, deps: [], origin: null, pattern: null, provider: 'hub',
        offer: { problem: null, does: null, take_when: null, dont_take_when: null }
      });
    }
  }
  return out;
}

/**
 * Собирает приоритизированный план действий из аудита и проверок реестра.
 * Приоритет — это ответ на вопрос «что случится, если не сделать».
 *   P0 — хаб говорит неправду: записи нет, репозитория нет, ссылка мертва.
 *   P1 — сейчас мешает другой лаборатории или пользователю.
 *   P2 — гигиена: расхождение реестра с реальностью, долг, улучшение.
 * Прежняя шкала называла P1 «дрейфом», и туда попадало всё неудобное.
 * Дрейф — это P2: он не ломает никого сегодня, он искажает картину завтра.
 */
export function buildPlan({ audit, validateResult, labs, graph, org = null }) {
  const actions = [];
  const push = (a) => actions.push({ ...a, id: `A-${String(actions.length + 1).padStart(3, '0')}` });

  // Действия планируются только по активному составу. Отложенная лаборатория
  // может быть недоступна, не иметь тестов или нарушать стандарт — это её дело
  // и знание хаба, но не задача экосистемы. Владелец вернёт её в состав — задачи
  // появятся сами.
  for (const f of audit) {
    if (!mustComply(f)) continue;
    if (f.findings.some((x) => x.code === 'UNREACHABLE' || x.code === 'NO_REPO')) {
      push({
        priority: 'P0',
        target: f.id,
        code: 'FIX_REGISTRY_LINK',
        title: `исправить ссылку на репозиторий ${f.id}`,
        why: 'лаборатория в реестре есть, но её кода нет — данные хаба ложны',
        kind: 'registry',
        effort: 'S',
      });
    }
  }

  // Паттерны, заявленные как используемые, но не подтверждённые репозиторием.
  const byId = new Map(audit.map((a) => [a.id, a]));
  for (const lab of labs) {
    const f = byId.get(lab.id);
    if (!f?.reachable) continue;
    if (!mustComply(f)) continue;
    const uses = Array.isArray(lab.usesPatterns) ? lab.usesPatterns : [];
    const frameworks = Array.isArray(f.frameworks) ? f.frameworks : [];
    const deps = Array.isArray(f.deps) ? f.deps : [];
    const scripts = Array.isArray(f.scripts) ? f.scripts : [];
    const hasUi = frameworks.includes('react');
    if (uses.includes('P-0001') && !hasUi) {
      push({
        priority: 'P2',
        target: lab.id,
        code: 'PATTERN_CLAIM_UNBACKED',
        title: 'заявлен P-0001 без UI-фреймворка',
        why: 'реестр обещает единый интерфейс там, где его физически не может быть',
        kind: 'registry',
        effort: 'S',
      });
    }
    if (uses.includes('P-0004') && !deps.includes('labs-rng') && !deps.some((x) => /seed|random|rng/i.test(x))) {
      push({
        priority: 'P2',
        target: lab.id,
        code: 'RNG_UNBACKED',
        title: 'заявлен P-0004 без генератора с сидом',
        why: 'детерминизм нельзя задекларировать — он либо в коде, либо его нет',
        kind: 'code',
        effort: 'M',
      });
    }
    if (uses.includes('P-0003') && f.reachable === false) {
      push({
        priority: 'P2',
        target: lab.id,
        code: 'URL_STATE_UNVERIFIED',
        title: 'проверить P-0003 (состояние в адресе)',
        why: 'паттерн требует теста «открыть → изменить → скопировать → открыть»',
        kind: 'test',
        effort: 'S',
      });
    }
    for (const finding of f.findings || []) {
      if (finding.code === 'NO_STANDARDS_MIRROR') {
        push({
          priority: 'P1',
          target: lab.id,
          code: 'SYNC_STANDARDS',
          title: 'скопировать standards/ в лаборатории (PR-14)',
          why: 'стандарт заявляет одинаковую папку во всех репозиториях — сейчас это неправда',
          kind: 'sync',
          effort: 'M',
        });
      }
      if (finding.code === 'STALE_MIRROR') {
        push({
          priority: 'P2',
          target: lab.id,
          code: 'UPDATE_MIRROR',
          title: 'обновить копию стандарта в лабораториях',
          why: finding.text,
          kind: 'sync',
          effort: 'S',
        });
      }
      if (finding.code === 'USES_UNBACKED') {
        push({
          priority: 'P2',
          target: lab.id,
          code: 'LINK_OR_DROP_PACKAGES',
          title: 'подключить заявленные пакеты или снять заявку',
          why: finding.text,
          kind: 'registry',
          effort: 'S',
        });
      }
      if (finding.code === 'EMOJI_AS_ICON') {
        push({
          priority: 'P2',
          target: lab.id,
          code: 'REPLACE_EMOJI',
          title: 'заменить эмодзи на иконки lucide (ICON-01)',
          why: finding.text,
          kind: 'code',
          effort: 'S',
        });
      }
      if (finding.code === 'TEMPLATE_NAME') {
        // Не косметика: без имени проект нельзя опубликовать как labs-*
        // и нельзя отличить от соседа в зависимостях.
        push({
          priority: 'P2',
          target: lab.id,
          code: 'RENAME_PACKAGE',
          title: 'переименовать пакет: осталось имя шаблона',
          why: finding.text,
          kind: 'code',
          effort: 'S',
        });
      }
      if (finding.code === 'NO_LAB_TOKENS' || finding.code === 'HARDCODED_COLORS') {
        push({
          priority: 'P1',
          target: f.id,
          code: 'ADOPT_LAB_TOKENS',
          title: 'перевести стили на токены LABS (UI-01)',
          why: finding.text,
          kind: 'code',
          effort: 'M',
        });
      }
      if (finding.code === 'NONDETERMINISTIC_CODE') {
        push({
          priority: 'P1',
          target: f.id,
          code: 'REMOVE_MATH_RANDOM',
          title: 'убрать Math.random() — заявлен P-0004, но код недетерминирован',
          why: finding.text,
          kind: 'code',
          effort: 'L',
        });
      }
      if (finding.code === 'MATH_RANDOM_ADVISORY') {
        push({
          priority: 'P2',
          target: f.id,
          code: 'OFFER_RNG',
          title: 'предложить seeded-генератор (P-0004)',
          why: finding.text,
          kind: 'strategy',
          effort: 'M',
        });
      }
      if (finding.code === 'WORK_NOT_MERGED') {
        // Не «ещё одно улучшение», а причина, по которой аудит вообще врал:
        // вся работа лаборатории лежит в ветке и не видна никому снаружи.
        push({
          priority: 'P1',
          target: lab.id,
          code: 'MERGE_WORK_BRANCH',
          title: 'вливать рабочую ветку в main',
          why: finding.text,
          kind: 'process',
          effort: 'S',
        });
      }
      if (finding.code === 'NO_CI' || finding.code === 'NO_TESTS' || finding.code === 'NO_TEST_SCRIPT') {
        const titles = {
          NO_CI: 'добавить CI: проверки не запускаются автоматически',
          NO_TESTS: 'добавить тесты',
          NO_TEST_SCRIPT: 'добавить скрипт test — тесты нечем запускать',
        };
        push({
          priority: 'P2',
          target: lab.id,
          code: 'ADD_QUALITY_GATE',
          title: titles[finding.code] || `включить проверки качества (${finding.code})`,
          why: finding.text,
          kind: 'code',
          effort: 'M',
        });
      }
    }
  }

  // Полнота реестра. Но «вне реестра» ≠ «пробел»: версии идеи, которая уже
  // зарегистрирована, — это история, а не долг. parts.lab.proto-1..3 не требуют
  // трёх карточек, у идеи parts.lab уже есть одна.
  const orgScan = org || null;
  if (orgScan?.unregistered?.length) {
    const ideas = classifyUnregistered(orgScan.unregistered);
    const registeredIds = (labs || []).map((l) => l.id);
    const { pending, history } = summarizeIdeas(ideas, registeredIds);

    if (pending.length) {
      const preview = pending
        .slice(0, 5)
        .map((i) => (i.kind === 'idea' ? `${i.name} (${i.versions.length} версий)` : i.name))
        .join(', ');
      push({
        priority: 'P1',
        target: orgScan.owner,
        code: 'REGISTER_MISSING_REPOS',
        title: `внести в реестр ${pending.length} идей или явно исключить`,
        why: `в организации ${orgScan.total}: собственных ${orgScan.own.length}, форков ${orgScan.forks.length}; реестр знает ${labs?.length ?? '?'}. Не зарегистрированы: ${preview}${pending.length > 5 ? '…' : ''}`,
        kind: 'registry',
        // Это вопрос к владельцу, а не работа лаборатории: чужой репозиторий
        // не обязан регистрироваться сам. Владелец ведёт состав (H-9).
        ownerAction: true,
        effort: 'M',
      });
    }
    if (history.length) {
      // Не задача, а знание: старые версии не забыты и не мешают.
      orgScan.historyIdeas = history.map((i) => ({ name: i.name, versions: i.versions.length }));
    }
  }
  if (orgScan?.orphans?.length) {
    push({
      priority: 'P0',
      target: orgScan.owner,
      code: 'FIX_REGISTRY_ORPHAN',
      title: 'реестр ссылается на несуществующие репозитории',
      why: orgScan.orphans.join(', '),
      kind: 'registry',
      effort: 'S',
    });
  }

  // Проблемы самого реестра.
  for (const w of validateResult?.warnings || []) {
    if (w.includes('просрочено')) {
      const m = w.match(/registry\/labs\/([a-z0-9-]+)\.yaml|patterns\/(P-\d{4})/);
      push({
        priority: 'P1',
        target: m?.[1] || m?.[2] || 'unknown',
        code: 'REVIEW_OVERDUE',
        title: `назначить ревью: ${m?.[1] || m?.[2] || w.slice(0, 60)}`,
        why: 'просроченное ревью — единственный сигнал, что лаборатория заброшена',
        kind: 'registry',
        effort: 'S',
      });
    }
    if (w.includes('никто не provides')) {
      const pid = w.match(/P-\d{4}/)?.[0];
      push({
        priority: 'P2',
        target: pid,
        code: 'PATTERN_NO_CODE',
        title: `дать ${pid} код или понизить статус`,
        why: 'принятый паттерн без реализации — обещание, которое нельзя проверить',
        kind: 'pattern',
        effort: 'M',
      });
    }
  }

  // Организационные цели из реестра.
  const agentReady = (graph?.labs || []).filter((l) => l.agentReady).length;
  if (agentReady < 2) {
    push({
      priority: 'P2',
      target: 'ecosystem',
      code: 'AGENT_COVERAGE',
      title: `довести число лабораторий, готовых к агентам, до 2+ (сейчас ${agentReady})`,
      why: 'P-0005 остаётся гипотезой, пока нет двух подтверждений',
      kind: 'strategy',
      effort: 'L',
    });
  }

  // --- группировка: одно решение на класс проблемы, а не 17 копий ---
  const merged = new Map();
  for (const a of actions) {
    const key = `${a.priority}|${a.code}`;
    if (!merged.has(key)) {
      merged.set(key, { ...a, targets: [a.target] });
    } else {
      const m = merged.get(key);
      if (!m.targets.includes(a.target)) m.targets.push(a.target);
      // сохраняем самое конкретное объяснение
      if ((a.why || '').length > (m.why || '').length) m.why = a.why;
    }
  }
  const grouped = [...merged.values()].map((a) => ({
    ...a,
    target: a.targets.length === 1 ? a.targets[0] : `${a.targets.length} лабораторий`,
    scope: a.targets,
  }));

  const order = { P0: 0, P1: 1, P2: 2 };
  grouped.sort((a, b) => order[a.priority] - order[b.priority] || (a.code || '').localeCompare(b.code || ''));
  grouped.forEach((a, i) => (a.id = `A-${String(i + 1).padStart(3, '0')}`));
  return grouped;
}

/** Сводка состояния экосистемы в одной строке на измерение. */

/**
 * Гигиена реестра: всё ли, что реально существует в организации, учтено.
 *
 * Реестр отвечает на вопрос «что мы знаем». Он молчит о том, чего мы не знаем:
 * в организации 44 репозитория, а в реестре было 6. Поэтому хаб смотрит
 * на организацию сам, а не только на список, который ему дали.
 *
 * Классификация идёт по фактам, а не по названию:
 *  - снимок организации (все репозитории с fork/parent/датами/размером);
 *  - собственные репозитории без форка;
 *  - форки — это внешние проекты, взятые для изучения, а не лаборатории (REPOSITORIES-USED).
 */
export function scanOrganization(owner, knownRepos = [], snapshot = null) {
  const data = snapshot || ghJson(['api', `users/${owner}/repos?per_page=100&sort=updated`]);
  // Нужен parent.full_name: форк без источника — это «наш» проект или чужой,
  // взятый для изучения? Разница определяет, лаборатория это или референс.
  const result = {
    owner,
    total: 0,
    own: [],
    forks: [],
    // Сравниваем коротким именем: в реестре хранится URL, а в API — name.
    registered: new Set(knownRepos.map((r) => String(r).split('/').pop().toLowerCase())),
    unregistered: [],
    orphans: [],
    findings: [],
  };
  if (!data.ok || !Array.isArray(data.data)) {
    result.findings.push({ level: 'warn', code: 'ORG_UNREACHABLE', text: `не прочитан список репозиториев ${owner}` });
    return result;
  }

  for (const r of data.data) {
    if (!r?.name) continue;
    const row = {
      name: r.name,
      full: r.full_name,
      fork: !!r.fork,
      parent: r.parent?.full_name || r.source?.full_name || null,
      pushedAt: (r.pushed_at || '').slice(0, 10),
      size: r.size || 0,
      archived: !!r.archived,
      description: r.description || '',
    };
    result.total += 1;
    if (row.fork) {
      // Список репозиториев не отдаёт parent — только точечный запрос.
      // Без источника форк неотличим от собственного проекта, а это ровно
      // то различие, ради которого команда org и существует.
      if (!row.parent) {
        const one = ghJson(['api', `repos/${row.full}`]);
        if (one.ok) row.parent = one.data?.parent?.full_name || one.data?.source?.full_name || null;
      }
      result.forks.push(row);
      continue;
    }
    result.own.push(row);
    if (!result.registered.has(r.name.toLowerCase())) result.unregistered.push(row);
  }

  // Реестр ссылается на репозиторий, которого нет, — это хуже пропуска:
  // хаб обещает наблюдать за тем, чего не существует.
  const byName = new Set(data.data.map((r) => r.name.toLowerCase()));
  for (const repo of knownRepos) {
    const name = String(repo).split('/').pop().toLowerCase();
    if (!byName.has(name)) result.orphans.push(repo);
  }

  if (result.unregistered.length) {
    result.findings.push({
      level: 'warn',
      code: 'REPO_UNREGISTERED',
      text: `${result.unregistered.length} собственных репозиториев вне реестра: ${result.unregistered
        .slice(0, 4)
        .map((r) => r.name)
        .join(', ')}${result.unregistered.length > 4 ? '…' : ''} — хаб их не видит`,
    });
  }
  if (result.orphans.length) {
    result.findings.push({
      level: 'error',
      code: 'REGISTRY_ORPHAN',
      text: `реестр ссылается на отсутствующие репозитории: ${result.orphans.join(', ')}`,
    });
  }
  return result;
}

/**
 * Группировка по идее, а не по имени репозитория.
 *
 * `parts.lab.proto-1 → proto-2 → proto-3 → proto-4` — это НЕ четыре сущности
 * и не «линия»: это четыре версии одной идеи parts.lab. В реестре такой идее
 * соответствует одна карточка (последняя версия); ранние версии — история.
 *
 * Поэтому proto-N не считаются отдельными лабораториями и не требуют
 * регистрации: идея уже зарегистрирована.
 */
export function classifyUnregistered(unregistered = []) {
  const ideas = new Map();
  for (const r of unregistered) {
    // parts.lab.proto-3 → идея parts.lab, версия 3
    const m = r.name.match(/^(.+?)\.proto-(\d+)$/i);
    if (!m) {
      ideas.set(r.name, { name: r.name, kind: 'standalone', versions: [] });
      continue;
    }
    const idea = m[1];
    if (!ideas.has(idea)) ideas.set(idea, { name: idea, kind: 'idea', versions: [] });
    ideas.get(idea).versions.push({ repo: r.name, version: Number(m[2]), pushedAt: r.pushedAt, size: r.size });
  }
  for (const i of ideas.values()) i.versions.sort((a, b) => a.version - b.version);
  return [...ideas.values()];
}

/**
 * Сводит найденные идеи к тому, что реально требует решения владельца.
 * Версия, идея которой уже в реестре, — не пробел, а история.
 */
/** `mat.lab` и `mat` — одна идея: суффикс .lab не делает её другой. */
export function normalizeIdeaName(name) {
  return String(name).toLowerCase().replace(/\.lab$/, '');
}

export function summarizeIdeas(ideas = [], registeredIds = []) {
  const known = new Set(registeredIds.map(normalizeIdeaName));
  const pending = [];
  const history = [];
  for (const idea of ideas) {
    if (idea.kind === 'idea' && known.has(normalizeIdeaName(idea.name))) history.push(idea);
    else pending.push(idea);
  }
  return { pending, history };
}

export function healthSummary({ audit, actions }) {
  // Считать по всем шести — значит описывать не экосистему, а архив.
  // Основные метрики — по активному составу; отложенные — отдельной строкой,
  // чтобы знание не терялось, но и не выдавалось за состояние системы.
  const active = audit.filter((a) => mustComply(a));
  const deferred = audit.filter((a) => !mustComply(a));

  const reachable = active.filter((a) => a.reachable).length;
  const withMirror = active.filter((a) => a.hasSharedMirror).length;
  const withTests = active.filter((a) => a.hasTests).length;
  const withCi = active.filter((a) => a.hasCi).length;
  const findings = active.flatMap((a) => a.findings);
  const byCode = {};
  for (const f of findings) byCode[f.code] = (byCode[f.code] || 0) + 1;

  // Переиспользование — главная метрика, которой не было: размер экосистемы
  // ничего не говорит о её связности.
  const pkgClaimed = active.reduce((n, a) => n + (a.packages?.claimed?.length || 0), 0);
  const pkgInstalled = active.reduce((n, a) => n + (a.packages?.installed?.length || 0), 0);

  return {
    labs: active.length,
    reuse: {
      packagesClaimed: pkgClaimed,
      packagesInstalled: pkgInstalled,
      ratio: pkgClaimed ? Math.round((pkgInstalled / pkgClaimed) * 100) : null,
    },
    composition: {
      active: active.map((a) => a.id),
      deferred: deferred.map((a) => a.id),
      deferredLabs: deferred.length,
    },
    reachable,
    withStandardsMirror: withMirror,
    withTests,
    withCi,
    findingsByCode: byCode,
    actions: {
      P0: actions.filter((a) => a.priority === 'P0').length,
      P1: actions.filter((a) => a.priority === 'P1').length,
      P2: actions.filter((a) => a.priority === 'P2').length,
    },
  };
}

// ---------------------------------------------------------------------------
// Исполнитель. По умолчанию — dry run: показывает, что сделал бы.
// Реальная запись только с явным --apply и только через ветку, не в main.
// ---------------------------------------------------------------------------

export const ACTION_RUNNERS = {
  /** Проверка: лаборатория заявила паттерн, но код его не содержит. */
  PATTERN_CLAIM_UNBACKED: {
    dry: (a, ctx) => `понизить в registry/labs/${a.target}.yaml: убрать заявку на паттерн`,
    apply: null, // требует решения владельца: либо паттерн, либо заявка
  },
  RNG_UNBACKED: {
    dry: (a) => `добавить labs-rng в ${a.target} или снять P-0004 из uses.patterns`,
    apply: null,
  },
  ADOPT_LAB_TOKENS: {
    dry: (a) => {
      const list = (a.scope || [a.target]).join(', ');
      return `для ${list}: подключить standards/tokens/tokens.css, заменить разовые цвета на --lab-*, проверить npm run contrast`;
    },
    apply: null,
  },
  LINK_OR_DROP_PACKAGES: {
    dry: (a) => `для ${a.target}: либо добавить labs-пакет в dependencies, либо убрать его из uses.packages — заявка без подключения вводит в заблуждение`,
    apply: null,
  },
  REPLACE_EMOJI: {
    dry: (a) => {
      const list = (a.scope || [a.target]).join(', ');
      return `для ${list}: заменить эмодзи на lucide — размеры 16/20/24, stroke 2, цвет из --lab-*, aria-hidden или aria-label`;
    },
    apply: null,
  },
  REGISTER_MISSING_REPOS: {
    dry: (a) =>
      `для ${a.target}: по каждому репозиторию решить — лаборатория, предок (не регистрируется) или форк (референс, REPOSITORIES-USED). Регистрирует владелец: имя семьи не говорит, консолидирована ли лаборатория.`,
    apply: null,
  },
  FIX_REGISTRY_ORPHAN: {
    dry: (a) => `исправить ссылки реестра: ${a.why}`,
    apply: null,
  },
  MERGE_WORK_BRANCH: {
    dry: (a) => {
      const list = (a.scope || [a.target]).join(', ');
      return `для ${list}: влить arena-ветку в main после зелёных проверок; в чужом репозитории — только с подтверждения владельца (H-7)`;
    },
    apply: null,
  },
  OFFER_RNG: {
    dry: (a) => {
      const list = (a.scope || [a.target]).join(', ');
      return `для ${list}: предложить labs-rng и сид в адресе; заявку P-0004 не форсировать — это выбор владельца`;
    },
    apply: null,
  },
  REMOVE_MATH_RANDOM: {
    dry: (a) => {
      const list = (a.scope || [a.target]).join(', ');
      return `для ${list}: заменить Math.random() на seeded-генератор из labs-rng, сид — в адрес (P-0003 + P-0004)`;
    },
    apply: null, // массовая правка чужого кода — только с человеком
  },
  SYNC_STANDARDS: {
    dry: (a) => {
      const list = (a.scope || [a.target]).join(', ');
      return `для ${list}: ветка orchestration/sync-standards → cp -r standards/ shared/ → PR в каждый репозиторий`;
    },
    apply: null, // запись в чужой репозиторий: только по подтверждению владельца (H-7)
  },
  REVIEW_OVERDUE: {
    dry: (a) => `проставить review_by = сегодня + 90 дней в registry/labs/*.yaml`,
    apply: 'local-registry',
  },
  /** Паттерн описан в реестре, но кода нет — правим наши же данные, это безопасно. */
  PATTERN_NO_CODE: {
    dry: (a) => `понизить status в patterns/*.md до proposed для ${(a.scope || [a.target]).join(', ')}`,
    apply: 'local-patterns',
  },
  PATTERN_NO_CODE: {
    dry: (a) => `P-0003/P-0005: либо реализовать в provides, либо понизить status до proposed`,
    apply: 'local-registry',
  },
  ADD_QUALITY_GATE: {
    dry: (a) => {
      const list = (a.scope || [a.target]).join(', ');
      return `для ${list}: добавить скрипт test + каталог tests/ + workflow в .github`;
    },
    apply: null,
  },
  AGENT_COVERAGE: {
    dry: () => `выбрать 2 лаборатории-кандидата и добавить им interfaces.mcp + lab.yaml`,
    apply: null,
  },
};

/**
 * Прогон плана. Возвращает отчёт по каждому действию.
 * mode: 'dry' — только показать; 'apply' — выполнить только безопасные локальные.
 */
export function executePlan(actions, { mode = 'dry', registryDir, patternsDir } = {}) {
  const results = [];
  for (const a of actions) {
    const runner = ACTION_RUNNERS[a.code];
    if (!runner) {
      results.push({ id: a.id, code: a.code, status: 'manual', text: 'нет автоматического исполнителя — решает владелец' });
      continue;
    }
    if (mode === 'dry') {
      results.push({ id: a.id, code: a.code, status: 'dry-run', text: runner.dry(a) });
      continue;
    }
    if (!runner.apply) {
      results.push({
        id: a.id,
        code: a.code,
        status: 'blocked',
        text: 'требует подтверждения владельца: оркестратор не меняет чужие репозитории (H-7)',
      });
      continue;
    }
    if (runner.apply === 'local-patterns') {
      const ids = a.scope || [a.target];
      const changed = [];
      for (const pid of ids) {
        const file = fs.readdirSync(patternsDir).find((f) => f.startsWith(`${pid}-`));
        if (!file) continue;
        const full = path.join(patternsDir, file);
        const text = fs.readFileSync(full, 'utf8');
        if (/^status:\s*adopted$/m.test(text)) {
          fs.writeFileSync(full, text.replace(/^status:\s*adopted$/m, 'status: proposed'));
          changed.push(pid);
        }
      }
      results.push({
        id: a.id,
        code: a.code,
        status: changed.length ? 'applied' : 'noop',
        text: changed.length
          ? `понижено до proposed: ${changed.join(', ')} — паттерн без кода не должен быть принятым`
          : 'нечего менять: статусы уже корректны',
      });
      continue;
    }
    results.push({
      id: a.id,
      code: a.code,
      status: 'ready',
      text: `безопасное локальное изменение доступно (${runner.apply}); registry=${registryDir ?? 'registry/labs'}`,
    });
  }
  return results;
}
