# Backend checks — read only for changed backend behavior

Trace input, authorization, business rules, persistence and side effects through real callers. Inspect only relevant lanes:
- SQL/ORM: join cardinality, filtering vs aggregation, NULLs, deduplication, deterministic sort/pagination, parameter binding, N+1 and index needs grounded in actual query shape.
- State: transaction boundaries, partial failure, idempotency, retries, races, uniqueness and migration/deployment compatibility.
- Boundaries: ownership/tenant checks, validation, secrets and personal data in logs/responses, external-call failure and timeouts.
- Tests: production-path assertions for the concrete changed scenario; distinguish missing proof from a confirmed defect.
- Yii2: query mutation/reuse, ActiveRecord events/scopes, behaviors and access filters. Preserve the repository PHP version.
- Laravel: policies/guards, scopes, casts, observers, queued jobs and transaction dispatch behavior as implemented in the installed version.

Load only the detected framework's relevant code/docs. Do not create agents for every checklist item.
