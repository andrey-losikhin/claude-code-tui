---
description: Готовность к выкату: DoD, миграции, откат, CI, go/no-go. Ничего не выкатывает
---
Готовность к выкату: Definition of Done, миграции, откат, наблюдаемость, CI, совместимость, решение go/no-go. Не выкатывает и не мержит. $ARGUMENTS

## Входные данные

`$ARGUMENTS`: `<name>` (задача из `.docs/tasks/<name>`), ключи `lite:true` (без агента для мелких изменений), `mr:<iid>` (номер merge request в GitLab: статус CI и упавшие джобы; нужен `GITLAB_TOKEN`, только чтение), `base:` (по умолчанию из `.docs/flow-config.md`, иначе первая существующая из `origin/develop`, `origin/main`, `origin/master`), `extra:`.
Без `<name>` (изменения вне `/z-flow`): работай по `git diff HEAD` и найденным в `.docs/` артефактам; отсутствующее помечай `unknown`.

Справочники (пути для аудитора; основной процесс их не читает, кроме DoD и раздела F в режиме без агента): `~/.claude/skills-ref/z-quality/definition-of-done.md`, `~/.claude/skills-ref/z-quality/rationalizations.md`, `~/.claude/skills-ref/z-quality/plugins.md`, `~/.claude/skills-ref/z-quality/engineering-rules/F.md`.

---

## Шаг 0 - Сбор фактов (основной процесс, bash, без агентов)

```bash
grep -qx '.docs/' .git/info/exclude .gitignore 2>/dev/null || echo '.docs/' >> .git/info/exclude
git diff origin/<base>...HEAD > <WORK>/ship-diff.patch   # три точки; нет ветки на remote - git diff origin/<base>...<branch>; локально без ветки: git diff HEAD
git diff --stat origin/<base>...HEAD | tail -20
python3 ~/.claude/scripts/review_tools.py leftovers <WORK>/ship-diff.patch      # отладка, TODO, маркеры конфликта, похожие на секреты строки
python3 ~/.claude/scripts/review_tools.py guard <WORK>/ship-diff.patch --config .docs/flow-config.md   # снижение планки: подавления проверок, пропущенные/удалённые тесты, ослабленные пороги, зависимости
python3 ~/.claude/scripts/repo_rules.py check --base <base>
python3 ~/.claude/scripts/flow_tools.py verify .docs/tasks/<name> plan          # план не менялся после утверждения (и testplan, если есть)
```
CI: задан `mr:<iid>` и есть `GITLAB_TOKEN` - прочитай `~/.claude/skills-ref/z-ship/ci.md` и разбери упавшие джобы (результат -> `CI_STATUS`); иначе строка "CI не читался".
`WORK` = `.docs/tasks/<name>/ship/` (без `<name>`: `.docs/ship/local-<YYYY-MM-DD>/`). Найди и запомни пути (не содержимое): `tz.md`, `plan.md`, `testplan.md`, последний `run-*.md`, последний `review-*.md`, `flow.md`, `.docs/flow-config.md`. Отметь признаки риска по именам файлов и содержимому diff: миграции, auth/права, платежи, секреты/env, очереди/крон, публичные API.
Справочники плагина (через Glob, нет - не страшно): `~/.claude/plugins/cache/addy-agent-skills/agent-skills/*/skills/shipping-and-launch/SKILL.md` и `.../references/observability-checklist.md`.

## Шаг 1 - Аудитор (z-ship-auditor, sonnet)

**Без агента** (основной процесс заполняет `ship.md` сам по выводам шага 0: `leftovers`, `guard`, `repo_rules`, `flow_tools verify`, CI): при ключе `lite:true` (так вызывает `/z-flow` в режиме `lite`), либо если файлов не больше 3, `blast: low`, нет миграций, auth, платежей, секретов и публичных API. Проверка Definition of Done, откат и первый час - по тем же разделам, но по фактам шага 0; остальное `unknown`. Агент нужен во всех остальных случаях.

```
<ctx>NAME:<name> BASE:<base> RISK_FLAGS:<..> CI_NOTES:<из CLAUDE.md, до 600> REPO_RULES:<..>
LEFTOVERS:<вывод leftovers, значения секретов скрыты> GUARD:<вывод guard> REPO_RULES_CHECK:<вывод repo_rules.py> VERIFY:<вывод flow_tools verify> ENGINEERING_RULES:~/.claude/skills-ref/z-quality/engineering-rules/F.md</ctx>
Пути: TZ, PLAN, TESTPLAN, RUN, REVIEW, DIFF=<WORK>/ship-diff.patch, DOD=~/.claude/skills-ref/z-quality/definition-of-done.md, RATIONALIZATIONS=..., SHIPPING=<путь или "нет">, OBSERVABILITY=<путь или "нет">
Прочитай ~/.claude/skills-ref/z-ship/auditor-format.md и ответь строго в этом формате, только JSON.
```

## Шаг 2 - Проверка и сохранение (основной процесс)

1. Каждое `gap` и условие должно иметь проверяемое доказательство (цитата есть в файле: grep). Без доказательства переведи в `unknown` и отметь это. Оценку `ok` без доказательства тоже считай `unknown`.
2. `leftovers` с `kind: possible_secret` или `conflict_marker` - всегда `gap` (предупреди пользователя; значения не выводить). Находки `guard` с `sev: HIGH` (снижение планки) - `gap` в блоке `ci` и в DoD "Планка не снижена", пока причина не названа пользователем; `dependency_*` - проверь, что зависимости обновлялись осознанно (по одной, с чтением changelog).
2а. Замеры EXPLAIN: `python3 ~/.claude/scripts/explain_registry.py gate .docs/tasks/<name>` (в `<dir>` без флоу - `.docs/review/<slug>`). Код 1: каждый открытый запрос - `gap` в блоке выката со ссылкой на `explain.md` (снимается результатом в `load/` или `python3 ~/.claude/scripts/explain_registry.py accept`); новую просьбу не формируй.
3. `decision` пересчитай сам: `no_go`, если есть подтверждённый `gap` в данных, откате, секретах или падающем CI; `go_with_conditions`, если есть подтверждённые `gap` ниже или `unknown` в существенных пунктах; иначе `go`. Не смягчай по формулировке агента.
4. `.docs/tasks/<name>/ship.md` (перезаписывается при повторном прогоне, прошлое состояние не нужно): Решение, таблица DoD (пункт, статус, доказательство), блоки выката, `План отката` (условия срабатывания, шаги, база данных, время), `Выкат` (флаг с владельцем и сроком удаления, этапы, пороги из раздела F `engineering-rules/F.md` только если у сервиса есть мониторинг, иначе "наблюдаемости нет"), `Первый час после выката` (список проверок), что сообщить и кому, остаточные риски, рекомендация по безопасности. Затем `python3 ~/.claude/scripts/review_tools.py clean-dashes <файл>`. Токены: `python3 ~/.claude/scripts/flow_tools.py tokens .docs/tasks/<name> ship <subagent_tokens> "ship"`.
5. Если `security_pass_recommended.yes` или в diff есть auth, платежи, секреты, публичные эндпоинты: в ответе предложи `/z-flow <name> | security:sast` (запуск только по согласию пользователя, не автоматически).

## Правила

- Агент ничего не мержит, не выкатывает и не пушит; решение о выкате принимает человек. Нет git commit/push/checkout.
- Вывод на русском, кратко, без эмодзи, вместо длинного и среднего тире дефис.
- Протокол истины: утверждение без цитаты или команды - `unknown`; ничего не выдумывать.
- Ответ в чате: решение (go / go с условиями / no-go), список `gap` с доказательствами (кратко), текст отката одной-двумя строками, путь к `ship.md`.
