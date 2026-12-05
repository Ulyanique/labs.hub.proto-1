/**
 * labs.hub — read-only планировщик сверки стандарта с Drive.
 *
 * Второй независимый потребитель контракта `labs.sync-tool/1`
 * (standards/shared/SYNC-TOOL.md). Первый — proto-4. Стандарт прямо просит
 * проверить сценарий у второго потребителя прежде, чем выделять общий пакет;
 * хаб и есть этот второй потребитель.
 *
 * Что делает: читает локальные файлы `standards/`, сравнивает с переданным
 * снимком Drive и печатает JSON `labs.sync-plan/1` в stdout.
 *
 * Чего НЕ делает (по контракту): не ходит в сеть, не пишет в Drive, не удаляет,
 * не скачивает, не пишет receipt. Никакого `--apply`.
 *
 * Exit code: 0 — всё совпадает · 2 — нужен review · 1 — некорректный ввод/I/O.
 * Код 2 нельзя маскировать под успех: это сигнал «есть что смотреть».
 */
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';

const MAX_BYTES = 2 * 1024 * 1024;
const MAX_ENTRIES = 1000;

/** Снимок Drive, собранный вручную или коннектором. */
export function validateSnapshot(snapshot) {
  const errors = [];
  if (!snapshot || typeof snapshot !== 'object') return { errors: ['снимок не объект'] };
  if (snapshot.schema !== 'labs.drive-snapshot/1') {
    errors.push(`schema: ожидался labs.drive-snapshot/1, получен ${JSON.stringify(snapshot.schema)}`);
  }
  if (!Array.isArray(snapshot.files)) errors.push('files: ожидался массив');
  else if (snapshot.files.length > MAX_ENTRIES) errors.push(`files: ${snapshot.files.length} > ${MAX_ENTRIES}`);
  else {
    const seenId = new Set();
    const seenName = new Set();
    for (const [i, f] of snapshot.files.entries()) {
      const where = `files[${i}]`;
      if (!f || typeof f !== 'object') { errors.push(`${where}: не объект`); continue; }
      if (!f.id || typeof f.id !== 'string') errors.push(`${where}: нет id`);
      else if (seenId.has(f.id)) errors.push(`${where}: повтор id ${f.id}`);
      else seenId.add(f.id);
      if (!f.name || typeof f.name !== 'string') errors.push(`${where}: нет name`);
      else {
        // Одноимённые файлы в разных папках — норма (shared/README.md и
        // standards/README.md). Опасен только повтор имени в одном parent:
        // там имя перестаёт быть однозначным ключом.
        const key = `${f.parents?.[0] || '?'}/${f.name}`;
        if (seenName.has(key)) errors.push(`${where}: повтор ${key} — имя неоднозначно в одной папке`);
        else seenName.add(key);
      }
      if (f.name && (f.name.includes('/') || f.name.includes('\\') || f.name.includes('..'))) {
        errors.push(`${where}: traversal в имени`);
      }
      if (f.md5 !== undefined && f.md5 !== null && !/^[0-9a-f]{32}$/i.test(String(f.md5))) {
        errors.push(`${where}: md5 не 32 hex`);
      }
    }
  }
  return { errors };
}

/** Нормализация ответа коннектора Drive в формат снимка. */
export function normalizeSnapshot(raw) {
  return {
    schema: 'labs.drive-snapshot/1',
    folderId: raw.folderId,
    observedAt: raw.observedAt || new Date().toISOString().slice(0, 10),
    complete: raw.complete === true,
    files: (raw.files || []).map((f) => ({
      id: f.id,
      name: f.name,
      mimeType: f.mimeType || f.mime_type,
      parents: f.parents || [],
      md5: f.md5 || f.md5Checksum || f.md5_checksum || null,
    })),
  };
}

/**
 * Трёхсторонняя сверка: предок (манифест) → локальные байты → снимок Drive.
 * Timestamp не выбирает победителя; MD5 — предварительное сравнение, не подпись.
 */
export function buildSyncPlan({ root, manifest, snapshot, base = null } = {}) {
  const actions = [];
  const snapErrors = validateSnapshot(snapshot).errors.filter((e) => !e.startsWith('complete:'));
  const incomplete = !snapshot || snapshot.complete !== true;

  // Ключ — (parent, name), а не просто name: в Drive есть два разных README.md
  // (корень LABS и standards/), и склеивать их по имени нельзя.
  const remoteByName = new Map();
  const remoteByNameAll = new Map();
  for (const f of snapshot?.files || []) {
    remoteByName.set(`${f.parents?.[0] || '?'}/${f.name}`, f);
    if (!remoteByNameAll.has(f.name)) remoteByNameAll.set(f.name, []);
    remoteByNameAll.get(f.name).push(f);
  }

  // Локальный путь → удалённый файл. В Drive нет путей, есть parent+name,
  // поэтому снимок может объявить соответствие префиксов папкам (`roots`).
  // Без `roots` остаётся угадывание по одному имени, и одноимённые файлы
  // (два README.md) честно уходят в metadata-review, а не выбираются наугад.
  const roots = snapshot?.roots || null;
  const resolveRemote = (file) => {
    const baseName = path.basename(file);
    if (roots) {
      // Ключи манифеста относительны standards/, поэтому префиксы `roots`
      // сравниваются в той же системе координат.
      const norm = (k) => k.replace(/^standards\//, '');
      const prefixes = Object.keys(roots).sort((a, b) => norm(b).length - norm(a).length);
      const hit = prefixes.find((pfx) => {
        const p2 = norm(pfx);
        return p2 === '' || file.startsWith(p2);
      });
      if (hit) {
        const found = remoteByName.get(`${roots[hit]}/${baseName}`);
        if (found) return found;
      }
    }
    const stripped = file.replace(/^standards\//, '');
    const candidates = remoteByNameAll.get(path.basename(stripped)) || [];
    if (candidates.length === 1) return candidates[0];
    if (candidates.length > 1) return { ambiguous: candidates.map((c) => c.id) };
    return null;
  };

  const baseHashes = base && base.hashes ? base.hashes : manifest.files || {};
  const local = new Map();

  for (const [file, manifestSha] of Object.entries(baseHashes)) {
    const full = path.join(root, file);
    const baseName = path.basename(file);

    if (!fs.existsSync(full)) {
      actions.push({ file, status: 'missing-local', base: manifestSha, local: null, remote: null });
      continue;
    }

    const stat = fs.statSync(full);
    if (stat.size > MAX_BYTES) {
      actions.push({ file, status: 'unavailable', reason: `размер ${stat.size} > ${MAX_BYTES}`, base: manifestSha, local: null, remote: null });
      continue;
    }

    const bytes = fs.readFileSync(full);
    const localSha = crypto.createHash('sha256').update(bytes).digest('hex');
    const localMd5 = crypto.createHash('md5').update(bytes).digest('hex');
    local.set(file, localSha);

    const remote = resolveRemote(file);

    // Локальная копия должна сходиться с предком; иначе база испорчена.
    if (manifestSha && localSha !== manifestSha) {
      const remoteMatchesLocal = remote && !remote.ambiguous && remote.md5 && remote.md5 === localMd5;
      if (!remote) {
        actions.push({ file, status: 'invalid-base', reason: 'локальные байты не совпадают с предком', base: manifestSha, local: localSha, remote: null });
        continue;
      }
      if (remoteMatchesLocal) {
        // Файл правился и в Drive, и в копии одинаково — база просто отстала.
        actions.push({ file, status: 'download-review', reason: 'байты совпадают с Drive, но не с предком: обновить базу', base: manifestSha, local: localSha, remote: remote.id });
        continue;
      }
      if (remote.md5 && remote.md5 !== localMd5) {
        actions.push({ file, status: 'conflict', reason: 'и локально, и в Drive разошлись с предком', base: manifestSha, local: localSha, remote: remote.id });
        continue;
      }
      if (remote.ambiguous) {
        actions.push({ file, status: 'metadata-review', reason: `несколько файлов с именем ${baseName}`, base: manifestSha, local: localSha, remote: remote.ambiguous.join(', ') });
        continue;
      }
    }

    if (!remote) {
      actions.push({ file, status: incomplete ? 'missing-remote' : 'missing-remote', base: manifestSha, local: localSha, remote: null, note: incomplete ? 'листинг неполный — не вывод' : null });
      continue;
    }
    if (remote.ambiguous) {
      actions.push({ file, status: 'metadata-review', reason: `несколько файлов с именем ${baseName}`, base: manifestSha, local: localSha, remote: remote.ambiguous.join(', ') });
      continue;
    }
    if (!remote.md5) {
      actions.push({ file, status: 'unavailable', reason: 'Drive не дал checksum', base: manifestSha, local: localSha, remote: remote.id });
      continue;
    }
    if (remote.md5 === localMd5) {
      actions.push({ file, status: 'unchanged', base: manifestSha, local: localSha, remote: remote.id });
    } else {
      actions.push({ file, status: 'download-review', reason: 'Drive новее локальной копии', base: manifestSha, local: localSha, remote: remote.id });
    }
  }

  // Файлы, которых нет в базе: и локально, и в Drive — это новые документы.
  const known = new Set(Object.keys(baseHashes).map((f) => path.basename(f)));
  for (const f of snapshot?.files || []) {
    if (!known.has(f.name)) actions.push({ file: f.name, status: 'untracked-remote', base: null, local: null, remote: f.id });
  }

  const counts = actions.reduce((acc, a) => {
    acc[a.status] = (acc[a.status] || 0) + 1;
    return acc;
  }, {});
  const needsReview = actions.some((a) => a.status !== 'unchanged');

  return {
    schema: 'labs.sync-plan/1',
    tool: 'labs.hub',
    generatedAt: new Date().toISOString(),
    snapshot: {
      folderId: snapshot?.folderId || null,
      observedAt: snapshot?.observedAt || null,
      complete: snapshot?.complete === true,
      roots: roots || null,
    },
    totals: { files: actions.length, unchanged: counts.unchanged || 0, review: actions.length - (counts.unchanged || 0) },
    counts,
    errors: snapErrors,
    // Неполный листинг — не повод отбрасывать план, но повод не доверять
    // вердикту «файла нет в Drive».
    caveat: incomplete ? 'листинг Drive неполный: missing-remote не считается доказательством удаления' : null,
    actions,
    decision: snapErrors.length ? 'invalid' : needsReview || incomplete ? 'review' : 'clean',
    note: 'План — не разрешение на запись. Нужен ручной review и проверка байтов после обмена.',
  };
}

/** Exit code по контракту SYNC-TOOL. */
export function exitCodeFor(plan) {
  if (!plan || plan.decision === 'invalid') return 1;
  if (plan.decision === 'clean') return 0;
  return 2;
}

// --- CLI -------------------------------------------------------------------

function main(argv) {
  const args = argv.slice(2);
  const remoteIdx = args.indexOf('--remote');
  const remotePath = remoteIdx >= 0 ? args[remoteIdx + 1] : null;
  const root = process.cwd();

  if (!remotePath) {
    process.stderr.write('использование: node scripts/sync-plan.mjs --remote out/labs/drive-snapshot.json\n');
    return 1;
  }

  let raw;
  try {
    raw = JSON.parse(fs.readFileSync(path.resolve(root, remotePath), 'utf8'));
  } catch (e) {
    process.stderr.write(`не прочитан снимок ${remotePath}: ${e.message}\n`);
    return 1;
  }

  const manifestPath = path.join(root, 'standards', 'manifest.json');
  let manifest;
  try {
    manifest = JSON.parse(fs.readFileSync(manifestPath, 'utf8'));
  } catch (e) {
    process.stderr.write(`не прочитан manifest.json: ${e.message}\n`);
    return 1;
  }

  const snapshot = raw.schema === 'labs.drive-snapshot/1' ? raw : normalizeSnapshot(raw);
  const plan = buildSyncPlan({ root: path.join(root, 'standards'), manifest, snapshot });

  process.stdout.write(JSON.stringify(plan, null, 2) + '\n');
  return exitCodeFor(plan);
}

if (import.meta.url === `file://${process.argv[1]}`) {
  process.exitCode = main(process.argv);
}
