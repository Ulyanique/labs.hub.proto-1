# LABS — совместимое чтение ссылок на детали

Редакция `labs.part-link/1`, 2026-12-03. Статус **partial в proto-4**, не общий
универсальный URL-профиль и не подтверждение внедрения соседями.

## Источник и решение

Прочитаны `standards/state.md` (ST-01…08) и `src/app/store/urlState.ts` proto-3,
закреплённые на `f9537fa61b17c107b2efb9100ec9921b524256ed`:
https://github.com/Ulyanique/parts.lab.proto-3/tree/f9537fa61b17c107b2efb9100ec9921b524256ed

GitHub branch `arena/cbe7fd77-parts-lab-proto-3` при сверке всё ещё указывала на этот
SHA. Hashes прочитанных файлов — в `standards/conformance/part-link-v1/provenance.json`.
Source date 2026-12-04 — исходная метка документов, не дата нашего независимого теста.
URL API соседа здесь **не исполнялся**; прошлый CPU material replay — другой контракт.

Proto-3 уже читает query proto-4. Теперь proto-4 читает hash-формат ST-01 и свои
старые query-ссылки. Синтаксическая совместимость не равна одинаковой семантике
каталогов: `zinc`, `a2`, `finish`, `main`, `zinc_clear`, `stainless_a2` — не
автоматические синонимы. Нельзя менять марку сплава по сходству имени/цвета.

**Writer proto-4 намеренно остаётся query-based.** Импорт ссылки не переписывает
адрес. Полная миграция writer на ST-01/ST-02 и запись только отличий от defaults
отложены до согласования parameter/material IDs и независимого replay.

## Форматы и приоритет

| Вход | Чтение proto-4 |
|---|---|
| `?part=iso4017&p.size=M12&p.l=60&m.main=black_oxide` | Существующий формат: `p.` — параметры, `m.` — слоты |
| `#iso4017?size=M12&l=60&m_main=black_oxide` | Плоские ключи формы + именованный material slot |
| `#iso4017?m.main=black_oxide` | Другое явное написание именованного слота |
| `#iso4017?main=black_oxide` | Ключ, в точности совпавший с местным слотом |
| `#iso4017?material=black_oxide` | Legacy shorthand, только если у детали ровно один слот |
| `#iso4017?finish=a2` | Неизвестный для этого каталога параметр пропущен; материал не угадан |

- Непустой hash **целиком приоритетнее query**. Никакого merge параметров/материалов
  из двух ссылок, даже если hash неизвестный или повреждённый. `#` без содержимого
  считается пустым; тогда читается query.
- Неизвестный/unsafe ID, ошибка percent-decoding ID, превышение бюджета или ошибка
  resolver означают «ссылки нет». При старте — обычная `iso4017`, в открытой странице
  текущее состояние не изменяется. Не пытаемся открыть query под невалидным hash.
- ID декодируется один раз (`+` внутри hash ID не пробел). Пары — `URLSearchParams`;
  значения не декодируются повторно. Первый query `part`, последние повторные
  parameter/slot values — явная детерминированная политика.
- Явный именованный slot приоритетнее одноимённого flat-поля, затем single-slot
  `material`. Невалидный явный slot не заменяется менее приоритетным alias.
- Неизвестные ключи, параметры вида/языка/качества и чужие IDs материалов пропускаются.
  `p.` внутри hash не интерпретируется как flat-параметр. Query без `part` — не ссылка.

## Валидация и границы

Модули разделены: `src/utils/urlState.ts` — bounded syntax и query writer;
`src/interop/partLink.ts` — адаптация через **местный** catalog/form resolver;
`App.tsx` — применение состояния и browser events. Reader не зависит от DOM/React.

Параметры обрабатываются в порядке формы, не URL: варианты могут зависеть от
предыдущего размера/режима. Числа конечные; number input использует min/max/step,
числовые select — существующий nearest-choice resolver. Невалидный string option
отбрасывается, а не выбирает произвольный первый пункт. Строковые варианты вроде
`001` сохраняют идентичность; `false` остаётся boolean false. Пустые/NaN/Infinity
числа пропускаются. Slot должен присутствовать в options детали и materials каталога.

Локальные reader budgets (не новые универсальные нормы LABS): суммарно **16384
UTF-16 code units** hash+search; **128** пар; decoded key в итерации
URLSearchParams не длиннее **128**, decoded value — **1024** code units.
ID не длиннее 128. До создания URLSearchParams проверяется общий размер. Ключи
`__proto__`, `prototype`, `constructor` запрещены; каталог проверяется по own properties.
Ссылка — только данные, не code/JSON import. Это не защита от всех браузерных угроз.

## Browser lifecycle

- Cold start, `hashchange` и `popstate` используют один reader.
- Live link заменяет values/slots **только целевой детали**, не смешивает их с её
  прежними значениями; остальные детали в памяти сохраняются. Target внешний
  appearance снимается, hidden/hover/explode сбрасываются; Stage не remount.
- Чтение не меняет URL и не создаёт history entry. Browser Back/Forward работают
  с query-only и hash-ссылками. Реальные изменения hash самим пользователем могут
  создавать history entries — reader это не запрещает.
- Copy/Reset/выбор детали пишут через `replaceState`; writer удаляет старый hash,
  чтобы он не перекрыл новую query-ссылку. Копирование сохраняет параметры/слоты,
  но не JSON-правки, чужой graph/appearance, camera, quality, скрытые тела или тему.
- Live links проверяются по штатному каталогу, не импортируют пользовательские
  определения и не переносят localStorage соседнего приложения. В открытой странице
  JSON-override остаётся локальным; ссылка его не передаёт и не сертифицирует.

## Fixtures и воспроизведение

`standards/conformance/part-link-v1/suite.json` — **38 data-only cases** с явными
локальными ожиданиями: hash/query, precedence, legacy slots, encoding, duplicate
keys, invalid IDs/options, form normalization и unsafe keys. Они пригодны для
переноса, но ожидаемые материал/размеры привязаны к каталогу proto-4.

`src/interop/__tests__/partLink.test.ts` — suite плюс recipes budget, synthetic
number/boolean/dependent-select/multi-slot и round-trip default-конфигураций всего
местного каталога. `src/utils/__tests__/urlState.test.ts` сохраняет query regression
и проверяет, что writer не превращает objects/non-finite числа в строки формы.

```bash
npx vitest run src/interop/__tests__/partLink.test.ts src/utils/__tests__/urlState.test.ts
npm run verify
npm run test:browser
```

Production browser checks (`scripts/browser/part-links.mjs`, Sparticuz/Playwright)
проверяют cold hash с конфликтным query, live replacement, Stage identity,
копирование/reload, настоящий Back/Forward, invalid live ID, Reset и malformed
cold link. Это functional browser smoke, не pixel parity соседних приложений.
Установка/общие visual practices: [PROTO4-PRACTICES.md](PROTO4-PRACTICES.md).

## Статус LABS и следующий шаг

Это следующий узкий шаг LABS-002/014 после [material kit](MATERIAL-CONFORMANCE.md).
ST-01/03/05/06 чтение реализовано частично с явными местными правилами; ST-02 writer
и native share/fallback ST-07 не заявлены. Material replay у proto-3 и сведение UI
semantic tokens остаются самостоятельными задачами; соседние репозитории не менялись.

Следующий полезный эксперимент: один pair-link fixture с **явным** сопоставлением
parameter/material IDs для одной детали, независимый replay в двух приложениях,
после этого решение о hash writer/default-diff. Не вводить глобальный alias registry
без предметных доказательств. Универсальная часть — синтаксис, precedence, budgets
и lifecycle; конкретный домен/материалы не навязываются остальным проектам LABS.
