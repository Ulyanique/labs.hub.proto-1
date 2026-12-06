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
  const row = doc.querySelector('tr[data-lab="fx"]');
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
  doc.querySelector('tr[data-lab="fx"]')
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
  const row = doc.querySelector('tr[data-lab="mat"]');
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

test('drawer: инспектор открывается, фокус внутрь, ловушка Tab, закрытие', async () => {
  const dom = await open();
  const { window } = dom;
  const doc = window.document;
  const panel = doc.getElementById('panel-end');
  const btn = doc.querySelector('[data-open="panel-end"]');
  btn.click();
  assert.ok(panel.classList.contains('drawer-open'), 'drawer не открылся');
  assert.equal(panel.getAttribute('aria-modal'), 'true', 'нет роли диалога');
  assert.ok(panel.contains(doc.activeElement), 'фокус не перешёл в панель');

  // Ловушка должна охватывать все фокусируемые элементы, включая ссылки.
  const focusables = panel.querySelectorAll('a[href], button:not([disabled]), input, select, textarea, [tabindex]:not([tabindex="-1"])');
  const first = focusables[0];
  const last = focusables[focusables.length - 1];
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

test('навигация: список лабораторий только в таблице, без дубля в панели', async () => {
  // Левая панель повторяла реестр теми же шестью строками, но с меньшим
  // числом фактов. Дублирование убрано — проверяем, что оно не вернулось.
  const dom = await open();
  const doc = dom.window.document;
  assert.equal(doc.getElementById('panel-start'), null, 'левая панель вернулась');
  const rows = doc.querySelectorAll('[data-lab]');
  const inTable = doc.querySelectorAll('tr[data-lab]').length;
  assert.equal(rows.length, inTable, 'строки лабораторий есть вне таблицы — снова дубль');
  dom.window.close();
});

test('навигация: 01/02/03 ведут в существующие разделы', async () => {
  const dom = await open();
  const doc = dom.window.document;
  const links = [...doc.querySelectorAll('.toc a')];
  assert.ok(links.length >= 3, 'нет навигации по разделам');
  for (const a of links) {
    const id = a.getAttribute('href').slice(1);
    assert.ok(doc.getElementById(id), `ссылка ${a.getAttribute('href')} ведёт в пустоту`);
  }
  dom.window.close();
});


test('понятность: страница начинается с объяснения, а не с плана', async () => {
  // Владелец: «что это вообще такое, не разберёшься». Первый экран должен
  // отвечать «что это», а не показывать внутренний план работ.
  const dom = await open();
  const doc = dom.window.document;
  const hero = doc.querySelector('.hero');
  assert.ok(hero, 'нет сводки');
  assert.ok(hero.querySelector('.hero-title').textContent.length > 5, 'нет заголовка «что это»');
  assert.ok(hero.querySelector('.hero-lead').textContent.length > 40, 'нет объяснения');

  const labs = doc.getElementById('labs');
  const plan = doc.getElementById('orchestrator');
  // hero идёт до laboratories, план — после
  assert.ok(hero.compareDocumentPosition(labs) & 4, 'сводка не первая');
  assert.ok(labs.compareDocumentPosition(plan) & 4, 'план раньше лабораторий');
  dom.window.close();
});

test('понятность: сводка показывает факты, а не только объём', async () => {
  const dom = await open();
  const doc = dom.window.document;
  assert.equal(doc.querySelectorAll('.hero-facts > div').length, 4, 'не 4 ключевых числа');
  const found = [...doc.querySelectorAll('.hero-found li')];
  assert.ok(found.length > 0, 'не показано ни одной находки');
  // Число охвата должно быть числом, а не количеством действий.
  const nums = found.map((li) => Number(li.querySelector('.n').textContent));
  assert.ok(nums.every((n) => n > 0), `охват не посчитан: ${nums.join(', ')}`);
  dom.window.close();
});

test('компактность: план свёрнут, код задачи не на первом плане', async () => {
  const dom = await open();
  const doc = dom.window.document;
  const details = [...doc.querySelectorAll('.action details')];
  assert.ok(details.length >= 8, 'план не карточками');
  assert.ok(details.every((d) => !d.open), 'карточки раскрыты — экран занят');
  for (const d of details) {
    const sum = d.querySelector('.action-sum').textContent;
    assert.equal(/A-\d{3}/.test(sum), false, 'внутренний код виден в свёрнутой строке');
    assert.ok(d.querySelector('.action-scope').textContent.trim(), 'нет охвата в свёрнутой строке');
  }
  dom.window.close();
});
