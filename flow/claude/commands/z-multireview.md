---
description: Мультиагентное код-ревью ветки или MR с отчётом в .docs/
---
Мультиагентное код-ревью с сохранением отчёта. $ARGUMENTS

## Входные данные

Парси `$ARGUMENTS`: до `|` = branch/описание, ключи `delta:true` (повторный проход: только файлы, изменённые после прошлого прогона), `spec:` (текст ТЗ, путь к файлу ТЗ или ССЫЛКА на задачу monday), `task:<ссылка на задачу monday>` (то же, что `spec:` со ссылкой; удобно, когда ревьюишь чужую работу и ТЗ у тебя только ссылкой), `plan:` (путь к `plan.md`), `name:` (имя задачи из `/z-flow`), `mr:<iid>` (номер merge request в GitLab: подтягиваются незакрытые комментарии коллег и при необходимости diff; нужен `GITLAB_TOKEN`, см. `gitlab_tools.py`), `done:` (что заявлено сделанным; при `mr:<iid>` без `done:` берётся описание MR как заявление автора, недоверенное), `extra:`, `local:`, `base:`, `profile:` (`backend` - подключает хинты по фреймворку PHP/Yii/Laravel из `~/.claude/skills/z-backend-task-review/references/framework-hints.md`, если файл есть; в поставку не входит: агенты читают только раздел обнаруженного фреймворка).
`is_local`: true = только локальные изменения, false = смотреть git-ветку.
По умолчанию `is_local=true` если branch не указан явно.
`base`: целевая ветка MR. По умолчанию первая существующая из `origin/develop`, `origin/main`, `origin/master`.

`SLUG` = имя ветки с `/` → `-`, либо `local-YYYY-MM-DD` для локального ревью.
`RUN_DIR` = `.docs/review/<SLUG>/`; `STAMP` = `YYYY-MM-DD-HHMM`; `WORK` = `RUN_DIR/<STAMP>/` (все промежуточные файлы и отчёт прогона лежат под своим штампом: повторное ревью не перезаписывает артефакты прошлого, на которые ссылается старый отчёт). Перед записью: `mkdir -p WORK`, затем
`git check-ignore -q .docs || echo ".docs/" >> .git/info/exclude`.

`SPEC_FILE`: ТЗ ДОСЛОВНО и целиком (не обрезается).
Ссылка на задачу monday вместо ТЗ (`task:`, `spec:` со ссылкой `.../pulses/<itemId>` или ссылка в описании MR при `mr:<iid>`): прочитай `~/.claude/skills-ref/z-multireview/spec-from-monday.md` и выполни (только чтение monday). Если `spec:` - путь к существующему файлу, берётся он; иначе, если задан `name:` и есть `.docs/tasks/<name>/tz.md`, берётся этот файл; иначе, если `spec:` - текст, сохрани его как есть в `WORK/spec.md` и это `SPEC_FILE`; нет ТЗ - `SPEC_FILE:нет`. `SPEC` в контексте (первые 800 символов) нужен только агентам A-D; сверкой с ТЗ занимается агент G по файлу целиком. `PLAN_FILE` = `plan:` или `.docs/plan/<name>/plan.md` если есть. `DECISIONS_FILE` = `.docs/tasks/<name>/decisions.md` если есть (решения заказчика и пользователя меняют требования).

`GUIDES` = `~/.claude/skills/it-code-review/reference`. Если каталога нет - шаг гайдов пропускается, ревью идёт без них (отметь в "Что не проверялось").

---

## Шаг 0 - Сбор данных (основной процесс, bash, без агентов)

**0А - контекст проекта.** `test -f CLAUDE.md && head -60 CLAUDE.md` (если CLAUDE.md уже загружен в сессии - не перечитывай). Фреймворк и язык по манифесту, версии ключевых библиотек точечно, lock-файлы целиком НЕ читать:
- PHP: `jq -r '.packages[]|select(.name|test("^(yiisoft/yii2|laravel/framework|symfony/symfony)$"))|"\(.name)@\(.version)"' composer.lock`
- JS/TS: `jq '.dependencies,.devDependencies' package.json | head -30`; Python: `grep -iE "^(django|fastapi|flask|sqlalchemy)" requirements*.txt`; Go/Rust/Java аналогично точечным grep по манифесту.
Повторное ревью тех же изменений (из /z-flow, `local:true`): если в `RUN_DIR/*/context.md` уже есть `FRAMEWORK/LANG/LIBS/CLAUDE_MD` - возьми оттуда и пересчитай только diff, FILES и TIER.

**0Б - получить diff.**
- `is_local=true`: `git diff HEAD` (уже включает staged) + список новых файлов `git ls-files --others --exclude-standard`. Новые файлы читаются целиком как добавленные. Никакого fetch/checkout/remote.
- `is_local=false`: `git fetch origin`, затем `git diff origin/<base>...origin/<branch>` - **три точки** (от merge-base). Две точки подмешивают в diff изменения base, которых нет в ветке. Если ветки нет на remote - `git diff origin/<base>...<branch>`.

GitLab (только при `mr:<iid>`, либо `gitlab: yes` в `.docs/flow-config.md` и `gitlab_tools.py mr-find` находит открытый MR ветки): прочитай `~/.claude/skills-ref/z-multireview/gitlab.md` и выполни (только чтение; нет `GITLAB_TOKEN` - пропусти с пометкой в "Что не проверялось").
Сохрани полный diff в `WORK/diff-full.patch` (по нему работают `leftovers` и `guard`), затем пути, которые репозиторий не ревьюит: `python3 ~/.claude/scripts/review_tools.py filter-paths WORK/diff-full.patch WORK/diff.patch --config .docs/flow-config.md` (ключ `review_skip_paths:` - маски через запятую: сгенерированный код, lock-файлы, то, что уже проверяет CI; нет ключа - diff не меняется). Пропущенные файлы перечисли в "Что не проверялось". Дальше агенты и скрипты работают по `WORK/diff.patch`.
**Реестр находок** `RUN_DIR/ledger.jsonl` (общий для всех прогонов ветки): отпечаток находки (файл + цитата кода + class), статус `open|fixed|wrong|intentional|not_important|deferred` и причина. Пишется скриптом (`ledger-add` в шаге 4, `ledger-set` на гейте `/z-flow` или по ответу пользователя). По нему находка, которую пользователь уже отклонил, не возвращается, пока не изменился её код.
**Повторный проход (`delta:true`):** прочитай `~/.claude/skills-ref/z-multireview/delta.md` и выполни (дельта, `ROUND`, `ledger-check`, правило сходимости). Без `delta:true` - `ROUND:1`, `FIXLINES:нет`.
Утечки дублей: `python3 ~/.claude/scripts/impact_tools.py reuse WORK/diff.patch --rev <working|origin/<branch>> > WORK/reuse.json` (одноимённые определения вне диффа; подсказка для A, не находка). Получи `git diff --stat` и `wc -l` изменённых файлов.

**0В - уровень ревью и статанализ.**
`python3 ~/.claude/scripts/review_tools.py tier WORK/diff.patch` → `TIER`. Скрипт считает строки ПРОДАКШН-кода (тесты, `_data`, фикстуры, lock-файлы и сгенерированное не раздувают уровень, они выводятся отдельно как `test_and_data_lines`): `tiny` - до 80 строк прод-кода без SQL и рисковых путей; `normal` - 80-600 строк или в прод-коде есть SQL/запросы (поле `sql_files`); `high` - рисковые пути (миграции, auth, деньги, политики, секреты) или >600 строк прод-кода.
Правила репозитория детерминированно: `python3 ~/.claude/scripts/repo_rules.py check --base <base>` (размер новых файлов, описания классов и методов по `.docs/flow-config.md`) - вывод добавь в `STATIC`; нарушение правил репозитория - находка уровня MEDIUM (HIGH, если оно ломает CI), с пометкой "правило репозитория".
Детекторы классов дефектов, которые ревью чаще всего пропускало (кандидаты для агентов F и G, не находки): `python3 ~/.claude/scripts/detect_tools.py detect WORK/diff.patch --rev <working|origin/<branch>> > WORK/detectors.json` (гонки: чтение состояния и запись без транзакции и блокировки; варианты: соседние значения семейства констант, которые условие не затрагивает; внешние эффекты после commit; помощники защиты с местом определения; все чтения и записи ключей настроек). Места записи сущностей из требований ТЗ и плана (создатели, пути, поля, таблицы; до 5 терминов - названия классов, полей и таблиц, которые правило ТЗ ограничивает): `python3 ~/.claude/scripts/detect_tools.py writers <термины> --rev <rev> > WORK/writers.json`.
Влияние на далёкое детерминированно: `python3 ~/.claude/scripts/impact_tools.py impact WORK/diff.patch --rev <working|origin/<branch>> --graph graphify-out/graph.json --siblings <каталог> > WORK/impact.json`. Каталог соседних репозиториев - `siblings:` из `.docs/flow-config.md`, по умолчанию `~/Projects` (`siblings: нет` отключает; поиск только для чтения и только по изменённым таблицам SQL, маршрутам и ключам конфигурации); граф используется, только если `graphify-out/graph.json` есть. Скрипт перечисляет изменённые символы (сигнатура изменена, удалён или переименован, тело изменено), их потребителей ВНЕ диффа, таблицы, ключи конфигурации, маршруты, потребителей в соседних репозиториях и `blast: low|mid|high` с причинами. Подъём уровня по радиусу поражения: `tiny` -> `normal`, если `blast` не `low`; любой уровень -> `high`, если `blast=high` или `contract_change=true`. Уровень не понижается; причину подъёма запиши в итог отчёта. Дополнительно: находка `guard` с `sev: HIGH` или `possible_secret` в `leftovers` поднимает `tiny` до `normal` (снижение планки и секреты не ревьюятся одним агентом).
Сверка с ТЗ детерминированно (если есть `SPEC_FILE`): `python3 ~/.claude/scripts/impact_tools.py reqs SPEC_FILE > WORK/reqs.json`; если есть `PLAN_FILE`: `python3 ~/.claude/scripts/impact_tools.py scope WORK/diff.patch PLAN_FILE > WORK/scope.json` (файлы плана против файлов диффа: пропущенная реализация и правки вне плана).
Остатки в добавленных строках детерминированно: `python3 ~/.claude/scripts/review_tools.py leftovers WORK/diff-full.patch > WORK/leftovers.json`. Это находки без агентов (источник `[скрипт]`, `scope:changed`, цитата уже из diff): `debug_output` и `todo` - MEDIUM (LOW для `todo` в не продакшн-коде), `conflict_marker` - HIGH, `possible_secret` - HIGH и предупреждение пользователю в итоге (значение секрета в отчёт не попадает: в JSON оно скрыто). Эти находки идут прямо в survivors шага 4 мимо `verify` и скептика; агентам их не передавай (`LEFTOVERS:<число по видам>` в контекст).
Снижение планки детерминированно: `python3 ~/.claude/scripts/review_tools.py guard WORK/diff-full.patch --config .docs/flow-config.md > WORK/guard.json`. Вид и `sev` берутся из JSON, источник `[скрипт]`: HIGH - новое подавление проверки (`@phpstan-ignore`, `@psalm-suppress`, `phpcs:ignore`, `eslint-disable` и аналоги), пропущенный (`markTestSkipped`, `.skip`) или удалённый тест, стёртые проверки в тестовом файле, ослабленный порог линтера или CI (`level`, `errorLevel`, `|| true`, `allow_failure: true`), просроченное исключение; MEDIUM - заглушка (`Not implemented`, пустой `catch`), новая зависимость, `lock` изменён без `manifest`; LOW - изменён конфиг проверок или файл зависимостей. HIGH блокирует MR, если причина не названа в `done:`/ТЗ (тогда это вопрос пользователю, а не молчаливое принятие). Исключения репозитория - строки `guard_exception:` в `.docs/flow-config.md` (путь | вид | причина | срок). Правило: "ужесточение тихо, ослабление громко". Флаг `DEPS_CHANGED` (есть `dependency_*` или `lock_without_manifest`) включает чек-лист зависимостей для агентов B и D (раздел C `engineering-rules/C.md`). Размер изменения: если `prod_lines` больше ~1000, в итоге предложи разбить изменение (стопкой, по группам файлов, вертикальными срезами).
Справочники и подсказки (все необязательные, нет - пометка в "Что не проверялось"): `Glob ~/.claude/plugins/cache/addy-agent-skills/agent-skills/*/references/{security,performance,accessibility}-checklist.md` → `SEC_CHECKLIST`, `PERF_CHECKLIST`, `A11Y_CHECKLIST` (пути); `GRAPH_HINTS` - если есть `graphify-out/graph.json` (правила в `~/.claude/skills-ref/z-quality/plugins.md`): основной процесс по изменённым символам (классы и методы с изменённой сигнатурой или контрактом) запускает `graphify affected "<символ>"` и при нужде `graphify query "<символ>" --budget 800` по точным именам (код возврата 3 - неоднозначно, 4 - узла нет): вызывающие места и зависимые модули, до 800 символов (подсказка, не доказательство; подтверждается чтением кода). `UI_FILES`: `есть`, если в `FILES` есть `*.vue *.tsx *.jsx *.html *.phtml *.twig *.blade.php *.css *.less *.scss` или клиентский JS/TS (определяет основной процесс по списку файлов diff). Путь `RATIONALIZATIONS` = `~/.claude/skills-ref/z-quality/rationalizations.md` (агентам передавай абсолютный путь: `~` у них не раскрывается).
Статанализ как вход (best-effort, таймаут 120 с, не блокирует ревью): запусти уже настроенные в проекте линтеры/статанализ только на изменённых файлах (команды из CLAUDE.md или конфигов: phpcs/psalm/phpstan, eslint/tsc, ruff/mypy, golangci-lint), хвост вывода ≤40 строк в `WORK/static.txt` → `STATIC` (≤800 символов). Агентам: "не дублируй STATIC".

---

## Шаг 1 - CONTEXT_BLOCK

Сохрани в `WORK/context.md`:
```
BRANCH:<branch или "local"> BASE:<base> IS_LOCAL:<true|false>
REV:<"working tree" | "origin/<branch>">   # откуда брать номера строк
FILES:<файл:строк:+добавлено/-удалено,...> OVER300:<файлы>
FRAMEWORK:<> LANG:<> HAS_TESTS:<> LIBS:<name@ver,...>
CLAUDE_MD:<> TIER:<tiny|normal|high> STATIC:<≤800> REPO_PROMPTS:<пути> CI_NOTES:<≤600>
ROUND:<1|N> FIXLINES:<WORK/fixlines.json|нет> HIGH_MEANS:<review_high_means из flow-config, ≤400, или пусто> LOW_CAP:<review_low_cap или 5> SKIPPED_PATHS:<из filter-paths>
LEFTOVERS:<n debug, n todo, n conflict, n secret> GUARD:<n HIGH, n MEDIUM, n LOW> DEPS_CHANGED:<да|нет> GRAPH_HINTS:<≤800 или пусто> UI_FILES:<есть|нет>
BLAST:<low|mid|high> CONTRACT_CHANGE:<да|нет> IMPACT:WORK/impact.json
SPEC_FILE:<путь|нет> PLAN_FILE:<путь|нет> DECISIONS_FILE:<путь|нет> REQS:WORK/reqs.json SCOPE:WORK/scope.json MR_NOTES:<WORK/mr-notes.md|нет>
DETECTORS:WORK/detectors.json WRITERS:<WORK/writers.json|нет> AFFECTED_TESTS:<из impact.json> DELTA:<true|false> FIXED:<id и суть находок прошлого прогона, исправленных этой правкой, или пусто>
ENGINEERING_RULES:~/.claude/skills-ref/z-quality/engineering-rules.md
SEC_CHECKLIST:<путь|нет> PERF_CHECKLIST:<путь|нет> A11Y_CHECKLIST:<путь|нет> RATIONALIZATIONS:<путь>
SPEC:<800 символов> DONE:<400> EXTRA:<200>
DIFF_FILE:WORK/diff.patch   # DIFF_LINES:<N>
```

Diff **не обрезается**. Агенты читают `diff.patch` сами. Если в нём больше 1500 строк - читать кусками через `Read` с `offset/limit`, покрыть весь файл.

---

## Шаг 1.5 - Подбор гайдов

Гайды из `GUIDES` - чек-листы того, **что искать**. Они не являются источником находок: находка всегда должна опираться на код из diff.

Языковой гайд по `LANG`/`FRAMEWORK`:

| Стек | Файл |
|---|---|
| PHP, Yii, Yii2, Laravel, Symfony | `php.md` |
| Python | `python.md`; Django/DRF → + `django.md`; FastAPI → + `fastapi.md` |
| TypeScript / JS | `typescript.md`; React → + `react.md`; Vue → + `vue.md`; Angular → + `angular.md`; Svelte → + `svelte.md`; NestJS → + `nestjs.md` |
| Go / Rust / Java / Kotlin / C# / Ruby / Swift / Dart / C / C++ / Zig | `go.md` / `rust.md` / `java.md` (Java 8 → `java8.md`) / `kotlin.md` / `csharp.md` / `ruby.md` / `swift.md` / `dart.md` / `c.md` / `cpp.md` / `zig.md` |
| CSS/Less/Sass в diff | + `css-less-sass.md` |

Распределение по агентам (`LANG_GUIDE` - из таблицы выше):

| Агент | Гайды |
|---|---|
| A | `LANG_GUIDE`, `common-bugs-checklist.md`; если в diff async/потоки/очереди → `cross-cutting/async-concurrency-patterns.md` |
| B | `security-review-guide.md`; если в diff SQL → `cross-cutting/sql-injection-prevention.md`; если вывод HTML/шаблоны → `cross-cutting/xss-prevention.md`; плюс `SEC_CHECKLIST` (чек-лист плагина, только разделы под конструкции diff, в бюджет гайдов входит) |
| C | `cross-cutting/error-handling-principles.md`, `cross-cutting/n-plus-one-queries.md`; если в diff БД/кэш/горячие циклы - `PERF_CHECKLIST` (разделы про запросы и кэширование) |
| E (условный) | `PERF_CHECKLIST`, `A11Y_CHECKLIST` (только если `UI_FILES:есть`; бюджет гайдов не раздувай) |
| при `profile:backend` | всем агентам дополнительно раздел фреймворка из `framework-hints.md` (путь выше), только соответствующий `FRAMEWORK` |
| D | только при `TIER:high`: `architecture-review-guide.md` (при `normal` D работает по встроенному чек-листу без гайдов) |

**Бюджет гайдов:** не более 2 разделов или ~250 строк суммарно на агента; только Quick/Review Checklist и разделы, ключевое слово которых найдено в `WORK/diff.patch`. `code-quality-universal.md` и `performance-review-guide.md` не подгружаются (дублируют чек-листы агентов D и C).

Передавай агенту **пути**, не содержимое.

**Правила и промпты репозитория (обязательны, один проход, не отдельным вторым ревью).** У репозитория могут быть свои требования к ревью; они приоритетнее общих гайдов:
- `REPO_PROMPTS`: возьми из `.docs/flow-config.md` строки `review_prompts:` (список путей); если её нет - найди в корне репозитория файлы `*REVIEW*PROMPT*.md` и, если нашёл, СПРОСИ пользователя один раз ("использовать их как правила ревью этого репозитория?") и сохрани ответ строкой `review_prompts: <пути>` в `.docs/flow-config.md` (или `review_prompts: нет`), чтобы больше не спрашивать. Не придумывай имён, которых нет.
- Распределение: файл с `ARCH` в имени - агенту D; файл с `CODE` - агентам A, B, C; остальные - всем. Читать их по правилу гайдов (`grep -n '^#'` и нужные разделы по содержимому diff, целиком большие не читать); находки по ним тоже требуют evidence и проходят проверку скриптом.
- `CI_NOTES`: раздел CLAUDE.md репозитория про CI, линтеры и статанализ (например, требования psalm/phpcs к тестам, обязательные doc-блоки подавления) - до 600 символов. Агенты проверяют соблюдение этих правил как требований репозитория: нарушение, которое сломает пайплайн CI, - находка (HIGH, если блокирует мерж), даже если оно кажется стилистикой.
- `code_rules_note` и ключи `max_new_file_lines`, `doc_required` из `.docs/flow-config.md` - тоже правила репозитория: агенты проверяют их соблюдение (смысл описаний: что и зачем, а не повтор имени).
- Калибровка ревью репозитория (необязательные ключи `.docs/flow-config.md`, не спрашивай, если их нет): `review_high_means:` - что в этом репозитории считается HIGH (например, "запрос без фильтра по организации, ПДн в логах, миграция без обратной совместимости"; стиль и именование - не выше LOW); `review_low_cap:` - сколько LOW показывать в отчёте (по умолчанию 5, остальные одной строкой с числом); `review_skip_paths:` - маски путей, которые не ревьюятся. Если пользователь отклоняет находку как `intentional` (сделано намеренно) два раза по одному поводу, предложи ему дописать правило в `review_high_means` или CLAUDE.md репозитория (текст правила готовой строкой, запись после согласия).
- Эти правила специфичны для репозитория и никогда не переносятся на другие репозитории.

Правило чтения гайда (не целиком: `grep -n '^##'`, чек-лист и разделы под конструкции diff) есть в определениях агентов и в `agent-B.md`.

---

## Шаг 2 - Агенты (по уровню, параллельно)

Состав по `TIER`:
- `tiny`: ОДИН агент `model: sonnet` (`subagent_type: general-purpose`) с объединённым промптом: чек-листы A (логика) и C (ошибки и надёжность) агент читает сам из раздела "Чек-лист" файлов `~/.claude/agents/z-review-logic.md` и `~/.claude/agents/z-review-reliability.md` (путь в промпт), B (безопасность), общие правила и схему находки - из `~/.claude/skills-ref/z-multireview/agent-B.md` (путь в промпт); D не запускается; скептик не запускается (шаг 3 выполняет основной процесс).
- `normal`: A (`z-review-logic`), B (general-purpose), C (`z-review-reliability`) на sonnet. Агент D (архитектура: самый дорогой по токенам и самый шумный, по прошлым отчётам почти все находки LOW) на `normal` НЕ запускается; его проверку "нет ли готового аналога" заменяет детерминированный `impact_tools.py reuse` (результат `WORK/reuse.json` передаётся агенту A как подсказка: `REUSE`). D запускается (haiku) только если diff создаёт 2 и больше новых классов или файлов продакшн-кода, либо прод-кода больше 300 строк. C пропусти, если в diff нет IO/БД/очередей; B пропусти, если нет пользовательского ввода, SQL, шаблонов, авторизации.
- `high`: все четыре на sonnet.
- Агент F `z-regression-hunter` (`subagent_type: z-regression-hunter`, sonnet; при `high` - `model: opus`) запускается при `normal` и `high` всегда; при `tiny` только если `impact.json` показывает потребителей вне диффа (тогда уровень уже поднят). Он ищет, что изменение сломает ВНЕ диффа: потребители, контракты, SQL, конфигурация, события, старые данные, соседние репозитории. Не заменяет A-D.
- Агент G `z-spec-auditor` (`subagent_type: z-spec-auditor`, sonnet) запускается ВСЕГДА, когда есть `SPEC_FILE`, на любом уровне, включая `tiny`: несоответствие ТЗ - самая частая причина возврата задачи. Если `SPEC_FILE:нет`, в "Что не проверялось" напиши "сверка с ТЗ не выполнялась: ТЗ не передано".
- Агент S `z-sql-auditor` (`subagent_type: z-sql-auditor`, sonnet) запускается на ЛЮБОМ уровне, включая `tiny`, если в diff (при `delta:true` - в дельте) есть SQL: сырой SQL, query builder, репозитории, миграции (`*.sql`, `migrations/`, файлы `*Repository*`, вызовы `->where(`, `createCommand(`, `ORDER BY`). Он находит новые и изменённые запросы, определяет горячий путь, индексы и признаки риска и отмечает кандидатов на замер (`explain_required`) с готовым SQL; замеры ведёт общий реестр `explain.md`, а не отчёт. Источник находок `[S]`, схема находки та же плюс `needs_measure`. Нет SQL в diff - не запускай и в "Что не проверялось" не пиши.
- Агент E `z-web-auditor` (sonnet, `subagent_type: z-web-auditor`) добавляется при `normal` и `high`, только если в diff есть UI-файлы (`*.vue *.tsx *.jsx *.html *.phtml *.twig *.blade.php *.css *.less *.scss`, клиентский JS/TS). Схема находки та же, источник `[E]`.
Все выбранные - в одном сообщении (параллельно).

**Общие правила агентов B, D и `tiny` и схема находки** - в `~/.claude/skills-ref/z-multireview/agent-B.md` (агент читает его сам, основной процесс файл не читает и в промпт не вставляет). У `z-review-logic` и `z-review-reliability` эти правила уже в определении агента.

---

**Агент A - Корректность и логика**
`Agent({subagent_type: "z-review-logic"})`. Правила, чек-лист и схема находки уже в определении агента: общий блок `agent-B.md` не передавай. Промпт только:
```
<ctx>WORK/context.md</ctx>
DIFF: WORK/diff.patch   REV: <working|origin/<branch>>   REUSE: <WORK/reuse.json|нет>
Гайды: <пути>   GRAPH_HINTS: <из контекста>   RATIONALIZATIONS: <абсолютный путь>
```

---

**Агент B - Безопасность**
`Agent({subagent_type: "general-purpose", model: "sonnet"})`. Промпт только:
```
Прочитай ~/.claude/skills-ref/z-multireview/agent-B.md (общие правила, схема находки, задание агента B) и выполни.
<ctx>WORK/context.md</ctx>
DIFF: WORK/diff.patch   REV: <working|origin/<branch>>
Гайды: <пути>   GRAPH_HINTS: <из контекста>   RATIONALIZATIONS: <абсолютный путь>
```

---

**Агент C - Обработка ошибок и надёжность**
`Agent({subagent_type: "z-review-reliability"})`. Правила, чек-лист и схема находки уже в определении агента: общий блок `agent-B.md` не передавай. Промпт только:
```
<ctx>WORK/context.md</ctx>
DIFF: WORK/diff.patch   REV: <working|origin/<branch>>
Гайды: <пути>   GRAPH_HINTS: <из контекста>   RATIONALIZATIONS: <абсолютный путь>
```

---

**Агент S - SQL и замеры (если в diff или дельте есть SQL)**
`Agent({subagent_type: "z-sql-auditor"})`. Правила, порядок и схема ответа уже в определении агента. Промпт только:
```
MODE: review   <ctx>WORK/context.md</ctx>
DIFF: WORK/diff.patch (или WORK/delta.patch при delta)   REV: <working|origin/<branch>>   IMPACT: WORK/impact.json
FLOW_CONFIG: .docs/flow-config.md   TZ: <SPEC_FILE|нет>   EXPLAIN_FILE: <dir>/explain.md
```
Находки из `findings` идут в общий синтез с источником `[S]`, `queries` кладёшь в реестр: `python3 ~/.claude/scripts/explain_registry.py add <dir> '<json>'` (`<dir>` = `.docs/tasks/<name>`, без флоу `.docs/review/<slug>`; статусы `new|known|changed|assumed`). В отчёте одна строка "Замеры: <dir>/explain.md (`python3 ~/.claude/scripts/explain_registry.py status`)"; раздела "Требуется замер" и SQL замеров в отчёте нет.

**Агенты D, E, F, G** (по правилам состава выше): основной процесс их файлы НЕ читает. `subagent_type` и модель - по составу (D - haiku/sonnet general-purpose, E `z-web-auditor`, F `z-regression-hunter`, при `high` opus, G `z-spec-auditor`). Промпт:
```
Прочитай ~/.claude/skills-ref/z-multireview/agent-<D|E|F|G>.md и выполни задание из его блока кода. Значения полей (пути, REV, BASE, IMPACT, SCOPE, DETECTORS, WRITERS, DELTA, FIXED, SPEC_FILE, PLAN_FILE, DECISIONS_FILE, MR_NOTES, GRAPH_HINTS, RATIONALIZATIONS) бери из <ctx>WORK/context.md</ctx>; WORK = <абсолютный путь>.
```
Ответ G: `matrix`, `invariants`, `findings`, `questions` (разбор в шаге 2.5); F - массив находок с `rejected_candidates` последним элементом.

## Шаг 2.5 - Детерминированная проверка находок (основной процесс, без агента)

Собери JSON агентов A-F в `WORK/raw-findings.json` (один массив) и запусти. Агент G: `matrix` сохрани в `WORK/matrix.json`; его находки с `file`/`line`/`code` добавь в тот же массив, а находки без цитаты кода (`req_missing`, `req_partial`, `no_test`, `scope_creep`, `interpretation`) сохрани в `WORK/spec-findings.json` и проверь `python3 ~/.claude/scripts/impact_tools.py verify-req WORK/spec-findings.json SPEC_FILE` (цитата ТЗ должна быть подстрокой файла ТЗ, `searched` не пуст; иначе drop); выжившие идут в синтез как есть. Затем:
```bash
python3 ~/.claude/scripts/review_tools.py verify WORK/raw-findings.json <DIFF_FILE> <working|origin/<branch>> . --ledger RUN_DIR/ledger.jsonl [--fix-lines WORK/fixlines.json]   # --fix-lines только при ROUND > 1
```
Скрипт проверяет цитату `code` на `file:line` в ревизии (с допуском окна ±5 строк, поправляет номер строки, иначе drop), помечает `scope` (`changed` - строка среди добавленных в diff, `fix` - в строках исправления, `context` - иначе; `late:true` - строка была в diff ещё на прошлом круге), объединяет дубли (тот же файл, строки в пределах 3, одинаковый scope; остаётся высший sev, источники склеиваются), считает отпечаток `fp` (файл + цитата + class; записи реестра старого формата без class находятся вторым шагом), ставит `deferred_candidate` поздним MEDIUM/LOW вне опасных классов и сверяет с реестром: отклонённые раньше уходят в `suppressed`, повторы получают `repeat_of`, вернувшиеся исправленные - `reopened_of`. Результат: `survivors`, `dropped`, `suppressed`.
- Находки `scope:context` без `contract:true` НЕ блокируют MR и не нумеруются CR/H: они идут в отдельный раздел отчёта "Старые проблемы (вне MR)".
- Находки без `evidence` отбрасываются независимо от `conf`.

## Шаг 3 - Скептик (opus, условно)

> ВЫНЕСЕНО: шаг 3 (скептик): читать, когда доходишь до шага 3. Прочитай `~/.claude/skills-ref/z-multireview/step-3-skeptic.md` (Read) и выполни как написано; без чтения этот блок не выполнять.

## Шаг 3.5 - Проверка подозрений исполнением (условно)

> ВЫНЕСЕНО: только если есть подозрения с `repro.sql`. Прочитай `~/.claude/skills-ref/z-multireview/step-3-5-repro.md` (Read) и выполни. Подозрения с `repro.test` не исполняются: в отчёт разделом "Тесты, которые должны упасть".

## Шаг 4 - Синтез

1. Возьми survivors (шаг 2.5) + missed скептика (missed тоже прогони через `verify`) + находки скриптов `leftovers` и `guard` (`[скрипт]`, без `verify` и скептика; `sev` из JSON)
2. Удали из списка находки из `drop` скептика ТОЛЬКО если `why` содержит цитату кода или документации, которую основной процесс подтвердил (grep/Read по ревизии, либо запись в `docs`); drop без проверяемого доказательства не принимается, находка остаётся (скептик так же обязан опираться на факты, как и ревьюеры). Спорные CRITICAL/HIGH (drop без доказательства или противоречащий evidence) помечай `спорно` и выноси в отчёт отдельной строкой для решения пользователя. Исключение: `drop` с причиной вида "то же поведение у соседнего кода / не регресс" для находки CRITICAL/HIGH не удаляет её, а переносит в отчёт раздела "Остаточный риск" с цитатой соседнего кода; цитата доказывает отсутствие регресса, но не отсутствие дефекта.
3. Примени `reprio` (sev, line, conf; `add_sites` допиши в `sites` находки после проверки, что файл и строка существуют)
4. `conf` используется только для сортировки; оставляй находки, у которых evidence прошёл проверку и скептик (если он был) не поставил drop
5. Финальные id: CR-1 (critical), H-1 (high), M-1 (medium), L-1 (low)
6. Источник: `[A]` `[B]` `[C]` `[D]` `[E]` `[F]` `[G]` `[скрипт]` `[скептик]` или комбинации `[A+B]`
7. Подозрения (`suspicion:true`, conf 50-74) не нумеруются CR/H/M/L и не блокируют: нумеруй `S-1`, `S-2`, в отчёт - отдельный раздел с `verify_by`. Скептик подозрения не отбрасывает без проверяемого доказательства, но может повысить до находки (с цитатой).
7а. Находки S с `needs_measure:true` НЕ подозрения: не отбрасываются скептиком и не закрываются ответом "по умолчанию". Замер просится ОДИН раз и только пакетом через реестр: запрос со статусом `known` (уже в `explain.md`, SQL не менялся) заново не просится, результат есть - сверен с порогом (`python3 ~/.claude/scripts/explain_registry.py result`) и закрыт; `new`/`changed` (запрос вне плана или SQL изменился) - одна просьба `python3 ~/.claude/scripts/explain_registry.py ask <dir>` на гейте (в флоу гейт 4, без флоу в конце отчёта). Ревью и этапы по ожиданию результата не блокируются, блок MR только на итоге (`python3 ~/.claude/scripts/explain_registry.py gate`, делает z-ship). Снятие: результат приложен в `<dir>/load/` либо ответ "принимаю риск" через `python3 ~/.claude/scripts/explain_registry.py accept`. Если результата нет, в "Что не проверялось" пиши "запрос <id>: замер EXPLAIN не выполнен".
8. Находки G: `req_missing` и `req_contradicted` основного требования блокируют MR; их `sev` не понижай без цитаты кода. Матрицу `matrix.json` переноси в отчёт как раздел "Сверка с ТЗ", вопросы `questions` - в итог для пользователя.
9. При `ROUND` > 1: правило сходимости на синтезе - раздел "На синтезе" в `delta.md` (`deferred`, `reopened_of`).
10. Лимит LOW: показывай не больше `LOW_CAP` находок LOW (по `conf`), остальные одной строкой "ещё N LOW не показаны" с их `file:line`. В отчёте всегда пиши, сколько найдено и не показано (подавлено реестром, отложено, свёрнуто LOW), чтобы молчание не выглядело как отсутствие находок.
11. Финальные находки сохрани в `WORK/final.json` (массив: `id, sev, file, line, code, p, scenario, class, sites, src, scope, fp, late, deferred_candidate, deferred, repeat_of, reopened_of`; без находок - `[]`), затем `python3 ~/.claude/scripts/review_tools.py ledger-add RUN_DIR/ledger.jsonl WORK/final.json <STAMP>`; при `ROUND` > 1 - `ledger-set ... deferred` и `converge` по `delta.md`.

---

## Шаг 5 - Отчёт

> ВЫНЕСЕНО: шаг 5 и шаблон отчёта: читать перед записью отчёта. Прочитай `~/.claude/skills-ref/z-multireview/step-5-report.md` (Read) и выполни как написано; без чтения этот блок не выполнять.

## Правила

- Отчёт на русском. Код, id, CWE - английский.
- `is_local=true` → ТОЛЬКО `git diff HEAD` и `git ls-files --others --exclude-standard`. Никакого `git fetch`, `checkout`, `remote`.
- `is_local=false` → только `git fetch` и чтение (`git diff`, `git show`). Никакого `checkout` - рабочее дерево пользователя не трогать.
- spec/done как URL → попроси вставить текст напрямую.
- После сохранения: путь + 3-4 строки итога (можно ли мёржить и почему).
- Не добавляй проблемы которых нет в коде чтобы отчёт выглядел полным.
- Без эмодзи. После записи отчёта выполни `python3 ~/.claude/scripts/review_tools.py clean-dashes <отчёт>` (длинное и среднее тире -> дефис вне блоков кода).
- Метрики для самообучения (`metrics.jsonl`, `noise`): в `step-5-report.md`.
