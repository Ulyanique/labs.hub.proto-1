// Проверка поведения каталога в настоящем DOM.
// Статические тесты ловят разметку, но не порядок событий: меню открывалось
// и тут же закрывалось эхо-кликом, а иконки вставлялись без обёртки <svg>.
// Здесь клики, касания и клавиатура прогоняются по-настоящему.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const HTML = fs.readFileSync(path.join(ROOT, 'catalog', 'index.html'), 'utf8');

let JSDOM;
try {
  ({ JSDOM } = await import('jsdom'));
} catch {
  JSDOM = null;
}

// jsdom — devDependency: без него поведенческие тесты не должны молча проходить.
if (!JSDOM) {
  throw new Error('jsdom не установлен: npm ci (devDependencies обязательны для тестов поведения)');
}

async function open() {
  const dom = new JSDOM(HTML, {
    runScripts: 'dangerously',
    url: 'http://localhost:4173/',
    pretendToBeVisual: true
  });
  await new Promise((r) => setTimeout(r, 120));
  return dom;
}

function rightClick(win, el, x = 10, y = 10) {
  el.dispatchEvent(new win.MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: x, clientY: y }));
}

function touch(win, el, x = 50, y = 60) {
  const ev = new win.Event('touchstart', { bubbles: true, cancelable: true });
  Object.defineProperty(ev, 'touches', { value: [{ clientX: x, clientY: y, target: el }] });
  el.dispatchEvent(ev);
}

test('меню: правый клик открывает меню с иконками', {}, async () => {
  const dom = await open();
  const { window } = dom;
  const doc = window.document;
  const row = doc.querySelector('.panel-start [data-lab="fx"]');
  assert.ok(row, 'нет строки каталога');
  rightClick(window, row);
  const menu = doc.getElementById('menu-lab');
  assert.equal(menu.hidden, false, 'меню не открылось');
  assert.equal(menu.querySelectorAll('.menu-item').length, 4, 'не тот набор пунктов');
  // Иконка без обёртки <svg> не рисуется: <path> сам по себе невидим.
  assert.equal(menu.querySelectorAll('.menu-item svg').length, 4, 'иконки не отрисованы');
  assert.ok(doc.getElementById('menu-layer').classList.contains('open'), 'слой меню не открыт');
  dom.window.close();
});

test('меню: Shift+F10 открывает, Esc закрывает', {}, async () => {
  const dom = await open();
  const { window } = dom;
  const doc = window.document;
  doc.querySelector('.panel-start [data-lab="fx"]')
    .dispatchEvent(new window.KeyboardEvent('keydown', { key: 'F10', shiftKey: true, bubbles: true, cancelable: true }));
  assert.equal(doc.getElementById('menu-lab').hidden, false, 'меню не открылось с клавиатуры');
  doc.dispatchEvent(new window.KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  assert.equal(doc.getElementById('menu-lab').hidden, true, 'Esc не закрыл меню');
  dom.window.close();
});

test('меню: долгое нажатие открывает, эхо-клик не закрывает', {}, async () => {
  const dom = await open();
  const { window } = dom;
  const doc = window.document;
  const row = doc.querySelector('.panel-start [data-lab="mat"]');
  touch(window, row);
  await new Promise((r) => setTimeout(r, 600));
  assert.equal(doc.getElementById('menu-lab').hidden, false, 'удержание не открыло меню');

  // Браузер шлёт click сразу после touchstart — он не должен закрывать меню.
  doc.dispatchEvent(new window.MouseEvent('click', { bubbles: true, clientX: 50, clientY: 60 }));
  assert.equal(doc.getElementById('menu-lab').hidden, false, 'эхо-клик закрыл меню');

  // А обычный клик мимо — должен.
  await new Promise((r) => setTimeout(r, 400));
  doc.body.dispatchEvent(new window.MouseEvent('click', { bubbles: true, clientX: 900, clientY: 900 }));
  assert.equal(doc.getElementById('menu-lab').hidden, true, 'клик мимо не закрыл меню');
  dom.window.close();
});

test('меню: у паттерна свои действия, без «Выбрать»', {}, async () => {
  const dom = await open();
  const { window } = dom;
  const doc = window.document;
  const tr = doc.querySelector('[data-pattern="P-0001"]');
  assert.ok(tr, 'нет строки паттерна');
  rightClick(window, tr);
  const menu = doc.getElementById('menu-pattern');
  assert.equal(menu.hidden, false, 'меню паттерна не открылось');
  assert.equal(/Выбрать/.test(menu.textContent), false, 'паттерну предложено действие лаборатории');
  dom.window.close();
});

test('drawer: открытие, фокус внутрь, ловушка Tab, закрытие', {}, async () => {
  const dom = await open();
  const { window } = dom;
  const doc = window.document;
  const panel = doc.getElementById('panel-start');
  const btn = doc.querySelector('[data-open="panel-start"]');
  btn.click();
  assert.ok(panel.classList.contains('drawer-open'), 'drawer не открылся');
  assert.equal(panel.getAttribute('aria-modal'), 'true', 'нет роли диалога');
  assert.ok(panel.contains(doc.activeElement), 'фокус не перешёл в панель');

  const buttons = panel.querySelectorAll('button');
  const first = buttons[0];
  const last = buttons[buttons.length - 1];
  last.focus();
  doc.dispatchEvent(new window.KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true }));
  assert.equal(doc.activeElement, first, 'Tab уходит из drawer');
  first.focus();
  doc.dispatchEvent(new window.KeyboardEvent('keydown', { key: 'Tab', shiftKey: true, bubbles: true, cancelable: true }));
  assert.equal(doc.activeElement, last, 'Shift+Tab уходит из drawer');

  panel.querySelector('[data-close]').click();
  assert.equal(panel.classList.contains('drawer-open'), false, 'кнопка не закрыла drawer');
  assert.equal(doc.body.classList.contains('has-drawer'), false, 'затемнение осталось');
  dom.window.close();
});

test('drawer: панели взаимоисключают друг друга', {}, async () => {
  const dom = await open();
  const doc = dom.window.document;
  doc.querySelector('[data-open="panel-end"]').click();
  assert.ok(doc.getElementById('panel-end').classList.contains('drawer-open'), 'инспектор не открылся');
  doc.querySelector('[data-open="panel-start"]').click();
  assert.ok(doc.getElementById('panel-start').classList.contains('drawer-open'), 'каталог не открылся');
  assert.equal(doc.getElementById('panel-end').classList.contains('drawer-open'), false, 'обе панели открыты одновременно');
  dom.window.close();
});
