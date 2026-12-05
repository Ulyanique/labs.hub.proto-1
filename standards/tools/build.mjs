#!/usr/bin/env node
/**
 * Сборка и проверка общего стандарта лабораторий Ulyanique (LABS). Без зависимостей: только Node ≥ 20.
 * Скрипт одинаков во всех репозиториях и запускается из корня репозитория:
 *
 *   node standards/tools/build.mjs           # проверка: CSS сгенерирован из tokens.json, контраст, раскладка, манифест
 *   node standards/tools/build.mjs --write   # перегенерировать tokens.css, tailwind.css и manifest.json
 *
 * Что проверяется:
 *  - tokens/tokens.css и tokens/tailwind.css совпадают с генерацией из tokens/tokens.json;
 *  - контраст по WCAG 2.2 в обеих темах: текст ≥ 4,5 : 1 к фонам, граница поля и фокус ≥ 3 : 1 (ui-ux.md, UI-07);
 *  - решения LABS D-1 (скругление 0) и D-2 (24/28/44 px) из shared/DECISIONS.md;
 *  - keymap.json: у действий уникальные id и клавиши, клавиши предметных областей не заняты общими;
 *  - manifest.json: версия и SHA-256 каждого файла стандарта (по нему соседи сверяют, что копии одинаковы).
 */
import { createHash } from "node:crypto";
import { readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, relative, sep } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const VERSION = "0.5.1";
const write = process.argv.includes("--write");
const errors = [];

const tokens = JSON.parse(readFileSync(join(ROOT, "tokens/tokens.json"), "utf8"));
const HEADER = `/* Сгенерировано standards/tools/build.mjs из tokens.json (LABS ${VERSION}). Не править вручную. */\n`;

// ─────────────── CSS ───────────────

const GENERIC = new Set(["ui-sans-serif", "ui-monospace", "system-ui", "-apple-system", "sans-serif", "serif", "monospace"]);
const cssValue = (t) => {
  if (t.$type === "fontFamily") return t.$value.map((f) => (GENERIC.has(f) ? f : `"${f}"`)).join(", ");
  if (t.$type === "cubicBezier") return `cubic-bezier(${t.$value.join(", ")})`;
  return String(t.$value);
};
const groups = Object.entries(tokens).filter(([k]) => !k.startsWith("$"));
const entries = (group) => Object.entries(group).filter(([k]) => !k.startsWith("$"));

function tokensCss() {
  const colors = entries(tokens.color);
  const dark = colors.map(([n, t]) => `  --lab-color-${n}: ${t.$value};`);
  const light = colors.map(([n, t]) => `  --lab-color-${n}: ${t.$extensions["lab.light"]};`);
  const rest = groups
    .filter(([g]) => g !== "color")
    .flatMap(([g, group]) => entries(group).map(([n, t]) => `  --lab-${g}-${n}: ${cssValue(t)};`));
  return (
    HEADER +
    "\n/* Тёмная тема — по умолчанию; светлая — по системной настройке или data-theme=\"light\" на <html>. */\n" +
    `:root {\n  color-scheme: dark;\n${dark.join("\n")}\n${rest.join("\n")}\n}\n\n` +
    `:root[data-theme="light"] {\n  color-scheme: light;\n${light.join("\n")}\n}\n\n` +
    `@media (prefers-color-scheme: light) {\n  :root:not([data-theme]) {\n    color-scheme: light;\n${light.map((l) => "  " + l).join("\n")}\n  }\n}\n`
  );
}

/** Привязка к Tailwind CSS v4: bg-panel, text-ink-muted, text-label, tracking-label, rounded-control, h-control, ease-standard… */
function tailwindCss() {
  const lines = [
    ...entries(tokens.color).map(([n]) => `  --color-${n}: var(--lab-color-${n});`),
    ...entries(tokens.font).map(([n]) => `  --font-${n}: var(--lab-font-${n});`),
    ...entries(tokens.text).map(([n]) => `  --text-${n}: var(--lab-text-${n});`),
    ...entries(tokens.tracking).map(([n]) => `  --tracking-${n}: var(--lab-tracking-${n});`),
    ...entries(tokens.radius).map(([n]) => `  --radius-${n}: var(--lab-radius-${n});`),
    // Размеры — в пространстве spacing: h-control, h-field, min-w-touch, w-panel-start…
    ...entries(tokens.size).map(([n]) => `  --spacing-${n}: var(--lab-size-${n});`),
    ...entries(tokens.easing).map(([n]) => `  --ease-${n}: var(--lab-easing-${n});`),
    // Брейкпоинты в медиазапросах не могут ссылаться на переменные — только значения.
    ...entries(tokens.breakpoint).map(([n, t]) => `  --breakpoint-${n}: ${t.$value};`),
  ];
  return HEADER + "/* Подключать после @import \"tailwindcss\" и tokens.css. */\n\n" + `@theme inline {\n${lines.join("\n")}\n}\n`;
}

// ─────────────── контраст WCAG 2.2 ───────────────

const channel = (c) => {
  const s = c / 255;
  return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
};
const luminance = (hex) => {
  const h = hex.replace("#", "");
  const [r, g, b] = [0, 2, 4].map((i) => channel(parseInt(h.slice(i, i + 2), 16)));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
export const contrast = (a, b) => {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
};

function checkContrast() {
  const themes = {
    dark: (n) => tokens.color[n].$value,
    light: (n) => tokens.color[n].$extensions["lab.light"],
  };
  const text = ["ink", "ink-strong", "ink-muted", "ink-faint", "accent", "warn", "danger", "ok"];
  const surfaces = ["bg", "panel", "raise"];
  for (const [theme, c] of Object.entries(themes)) {
    for (const t of text)
      for (const s of surfaces) {
        const r = contrast(c(t), c(s));
        if (r < 4.5) errors.push(`контраст ${theme}: ${t} на ${s} = ${r.toFixed(2)} < 4,5`);
      }
    for (const s of ["bg", "panel"]) {
      const r = contrast(c("control"), c(s));
      if (r < 3) errors.push(`контраст ${theme}: control на ${s} = ${r.toFixed(2)} < 3`);
    }
    const r = contrast(c("accent-ink"), c("accent"));
    if (r < 4.5) errors.push(`контраст ${theme}: accent-ink на accent = ${r.toFixed(2)} < 4,5`);
    // Фокус — отдельный токен (LABS D-3): кольцо должно быть видно на любой поверхности.
    for (const s of surfaces) {
      const f = contrast(c("focus"), c(s));
      if (f < 3) errors.push(`контраст ${theme}: focus на ${s} = ${f.toFixed(2)} < 3`);
    }
  }
  // Решения LABS, проверяемые по значению (shared/DECISIONS.md).
  if (tokens.radius.control.$value !== "0px") errors.push(`D-1: radius.control = ${tokens.radius.control.$value}, ожидается 0px`);
  if (tokens.size.control.$value !== "24px" || tokens.size.field.$value !== "28px" || tokens.size.touch.$value !== "44px")
    errors.push("D-2: высоты control/field/touch должны быть 24/28/44 px");
}

// ─────────────── раскладка клавиш ───────────────

function checkKeymap() {
  const km = JSON.parse(readFileSync(join(ROOT, "keymap.json"), "utf8"));
  const ids = new Set();
  const keys = new Map();
  const claim = (a, owner) => {
    if (ids.has(a.id)) errors.push(`keymap: повтор id ${a.id}`);
    ids.add(a.id);
    for (const k of [...(a.code ?? []), ...(a.key ?? [])]) {
      const slot = `${a.mod ? "mod+" : ""}${k}`;
      if (keys.has(slot)) errors.push(`keymap: ${slot} занята и ${keys.get(slot)}, и ${a.id} (${owner})`);
      keys.set(slot, a.id);
    }
    if (!a.code?.length && !a.key?.length) errors.push(`keymap: у ${a.id} нет клавиши`);
  };
  for (const a of km.actions) claim(a, "общая");
  for (const [domain, list] of Object.entries(km.domain)) for (const a of list) claim(a, domain);
}

// ─────────────── манифест ───────────────

function files(dir) {
  return readdirSync(dir).flatMap((name) => {
    const p = join(dir, name);
    return statSync(p).isDirectory() ? files(p) : [p];
  });
}
function manifest() {
  const list = files(ROOT)
    .map((p) => relative(ROOT, p).split(sep).join("/"))
    .filter((p) => p !== "manifest.json")
    .sort();
  const sha = Object.fromEntries(
    // Переводы строк нормализуются: на Windows с core.autocrlf хэш не должен меняться.
    list.map((p) => [p, createHash("sha256").update(readFileSync(join(ROOT, p), "utf8").replace(/\r\n/g, "\n")).digest("hex")]),
  );
  return JSON.stringify({ standard: "LABS", version: VERSION, files: sha }, null, 2) + "\n";
}

// ─────────────── запуск ───────────────

const generated = { "tokens/tokens.css": tokensCss(), "tokens/tailwind.css": tailwindCss() };
for (const [p, text] of Object.entries(generated)) {
  const path = join(ROOT, p);
  if (write) writeFileSync(path, text);
  else {
    let current = "";
    try {
      current = readFileSync(path, "utf8");
    } catch {
      /* файла нет */
    }
    if (current.replace(/\r\n/g, "\n") !== text) errors.push(`${p} устарел: выполните node standards/tools/build.mjs --write`);
  }
}
checkContrast();
checkKeymap();
const m = manifest();
if (write) writeFileSync(join(ROOT, "manifest.json"), m);
else if (readFileSync(join(ROOT, "manifest.json"), "utf8").replace(/\r\n/g, "\n") !== m)
  errors.push("manifest.json не соответствует файлам: файл стандарта изменён без пересборки (--write) и повышения версии");

if (errors.length) {
  console.error(`LABS ${VERSION}: ${errors.length} ошибок\n  ${errors.join("\n  ")}`);
  process.exit(1);
}
console.log(`LABS ${VERSION}: ${write ? "файлы пересобраны" : "стандарт согласован"} (${Object.keys(JSON.parse(m).files).length} файлов)`);
