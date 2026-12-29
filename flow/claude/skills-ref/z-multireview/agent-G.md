**Агент G - Соответствие ТЗ (всегда, когда есть SPEC_FILE)**
`Agent({subagent_type: "z-spec-auditor"})`
```
SPEC_FILE: <путь>   REQS: WORK/reqs.json   PLAN_FILE: <путь|нет>   DECISIONS_FILE: <путь|нет>   SCOPE: WORK/scope.json (если есть)
DIFF: WORK/diff.patch   CTX: WORK/context.md   REV: <working|origin/<branch>>   MR_NOTES: <WORK/mr-notes.md|нет>   RATIONALIZATIONS: <абсолютный путь>
DETECTORS: WORK/detectors.json   WRITERS: <WORK/writers.json|нет>

Сверь реализацию с ТЗ по инструкции агента z-spec-auditor: матрица требований (статус, `where`, `test`), литералы ТЗ против констант и условий кода, негативные требования, журнал решений, критерии приёмки плана, `planned_not_changed` и `changed_not_planned` из `scope.json`, тесты на каждое требование, толкования как вопросы.
Отдельно проверь ПОЛНОТУ правил ТЗ (шаг 10 инструкции): для каждого требования-правила ("не создавать X при Y", "всегда", "только", запрет, гарантия) перечисли все пути, где оно может нарушаться (создатели и места записи из `WRITERS`, точки входа: API, крон, консоль, очередь, ручной интерфейс, импорт, админка; варианты значений из `sibling_variants` детекторов; глубину иерархий родитель-потомок; старые состояния данных), и по каждому укажи, соблюдается ли оно, с `file:line`.
Только JSON-объект {"matrix":[...],"invariants":[{"rule":"..","req_id":"R3","paths":[{"where":"file:line или описание","enforced":"yes|no|unknown","evidence":"цитата"}]}],"findings":[...],"questions":[...]}.
```
