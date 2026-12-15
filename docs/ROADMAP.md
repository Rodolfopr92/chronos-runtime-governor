# Showcase roadmap

## v0.1.0

- standalone governor crate;
- HEAVY and INGEST pools;
- tracked job lifecycle;
- cancellation and timeout behavior;
- system sampler;
- SQLite and Vault diagnostics;
- React/Tauri console;
- self-contained browser simulation;
- CI and reviewer guide.

## v0.2.0

- priority classes within each pool;
- historical metrics charting;
- configurable policies through a guarded settings screen;
- structured tracing export;
- reproducible benchmark reports;
- signed desktop release artifacts.

## Deliberately out of scope

- cloud orchestration;
- multi-host scheduling;
- commercial billing;
- user accounts;
- pretending the browser simulation is a native governor.

## Native rollout evidence

See the [native verification plan](verification/FINAL_VERIFICATION_PLAN.md) and [acceptance report](verification/FINAL_ACCEPTANCE_REPORT.md) for test coverage and unresolved rollout gates. A green ordinary suite does not by itself qualify the strict service.
