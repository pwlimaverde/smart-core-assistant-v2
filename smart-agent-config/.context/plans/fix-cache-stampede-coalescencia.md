---
type: plan
name: "Correção de cache stampede e concorrência nos caches (moka)"
planSlug: fix-cache-stampede-coalescencia
description: "Coalescência de carga (moka try_get_with) e falha nunca cacheada nas permissões de fluxo do runtime_api, no TenantConfigCache da infrastructure_postgres e nos catálogos de fluxos e intenções do worker."
summary: "Três entregas em ordem: E1 permissões de fluxo sem envenenamento, E2 TenantConfigCache com coalescência e chave versionada, E3 CachePorTenant no worker. Origem: auditoria de performance de 13/12."
status: done
progress: 100
generated: "2026-12-13"
scaffoldVersion: "2.0.0"
agents:
  - type: "backend-specialist"
    role: "flow_permissions.rs, TenantConfigCache com moka, CachePorTenant do worker"
  - type: "test-writer"
    role: "Testes de concorrência (Barrier, JoinSet, multi_thread) e de não envenenamento"
  - type: "performance-optimizer"
    role: "Origem da auditoria; confere coalescência e jitter"
  - type: "code-reviewer"
    role: "Review de cada entrega antes do merge"
docs:
  - "architecture.md"
  - "testing-strategy.md"
  - "security.md"
phases:
  - id: "phase-p"
    name: "Planning"
    prevc: "P"
    agent: "architect-specialist"
    status: "completed"
  - id: "phase-r"
    name: "Review"
    prevc: "R"
    agent: "code-reviewer"
    status: "completed"
  - id: "phase-e"
    name: "Execution"
    prevc: "E"
    agent: "backend-specialist"
    status: "completed"
    required_sensors: [ci-verde]
    required_artifacts: [handoff-summary]
  - id: "phase-v"
    name: "Validation"
    prevc: "V"
    agent: "test-writer"
    status: "completed"
  - id: "phase-c"
    name: "Confirmation"
    prevc: "C"
    agent: "documentation-writer"
    status: "completed"
lastUpdated: "2026-12-13T14:05:51.171Z"
---

# Correção de cache stampede e concorrência nos caches (moka)

> Fonte da verdade técnica: [`plano_completo_fix-cache-stampede-coalescencia.md`](./fix-cache-stampede-coalescencia/plano_completo_fix-cache-stampede-coalescencia.md).
> Documentação auxiliar: [`info_aux_fix-cache-stampede-coalescencia.md`](./fix-cache-stampede-coalescencia/info_aux_fix-cache-stampede-coalescencia.md).
> Cópia de referência: `doc_dev/planejamento/43-plano-fix-cache-stampede-coalescencia.md`.
> Central de libs: `doc_dev/libs/rust/moka.md` (criado neste plano).

## Objetivo

Eliminar o check-then-act dos caches em memória do backend: uma carga por chave
em voo (coalescência), falha nunca gravada em cache, invalidação sem corrida e
expiração com jitter. O caso grave é o das permissões de fluxo: hoje uma falha
transitória do `GetUserFlowPermissions` grava `[]` no Redis por 30 s e o
atendente perde todos os fluxos.

## Entregas (fase E), nesta ordem

| # | Branch | Slug de execução | Escopo | Critério de aceite |
|---|---|---|---|---|
| E1 | `fix/flow-permissions-sem-envenenamento` | `fix-cache-flow-permissions` | moka no workspace + `Cargo.lock`; `runtime_api/src/flow_permissions.rs` com resolver único, coalescência de 2 s, falha não gravada, TTL Redis 30 ± 3 s; `main.rs` e `grpc_web.rs` delegam (assinaturas mantidas); remove `extrair_permissoes(_web)` duplicados | Testes: falha não grava cache; chamadas simultâneas → 1 consulta; fail-closed; TTL no intervalo. CI verde (branch e dev), deploy da dev verde, review sem achado aberto |
| E2 | `fix/tenant-config-cache-coalescencia` | `fix-cache-tenant-config` | `infrastructure_postgres/src/config_cache.rs` sobre `moka::future::Cache` com chave (tenant, época, geração), TTL 600 s + até 120 s, capacidade 10.000, invalidação por predicado; `CarregadorConfig` interno; `replicar_erro` | Testes: 100 concorrentes frios → carregador 1 vez; falha coalescida preserva `DbConnectionFailed` sem envenenar; invalidação durante carga em voo não reaproveita o velho. CI, deploy da dev e review como E1 |
| E3 | `fix/worker-catalogos-coalescencia` | `fix-cache-worker-catalogos` | `CachePorTenant<T>` (moka, TTL `SMARTCORE_FLUXOS_CACHE_TTL_SEGUNDOS`, padrão 30) para fluxos e intenções; erro não gravado; limpa `transferencia_ia.rs`; `fluxos_cache_respeita_ttl` com `com_ttl` | Teste: 100 chamadas → 1 carga; erro não gravado. CI, deploy da dev e review; ao final `runtime_api`, `worker` e `data_postgres` healthy na dev e `deploys.log` `status=ok` no commit final |

Fora do escopo (recomendações 4-6 da auditoria): `worker/src/config_tenant.rs`
(`OnceLock` para o TTL), `control_plane` OAuth CIMD, `local_engine` `media_cache`.

## O que o CI verifica (por entrega)

`cargo fmt --check`, `cargo clippy --all-targets --all-features -D warnings`,
`cargo test --workspace --lib --bins`, `cargo llvm-cov` (suíte completa,
cobertura em relatório), `cargo sqlx prepare --check`, `cargo audit` (inclui a
moka e as transitivas via `Cargo.lock`). O `deploy-dev.yml` faz o deploy, o smoke
e gera a beta `vX.Y.Z-beta.N`. **Não verificado:** comportamento sob carga real.

## Regras de execução

Sem compilar Rust no servidor (validação = CI); até 3 tentativas por falha de CI;
nada de `#[ignore]`, nada de baixar cobertura; nada de produção (tag `vX.Y.Z`,
`deploy-prod`, environment `prod`).

## Execução (preenchido durante a fase E)

| Entrega | Branch / commits | Merge na dev | CI dev | Deploy dev | Beta |
|---|---|---|---|---|---|
| Plano | `docs/fix-cache-stampede-plano` `a6092e1f` | `9d9ed41e` | 49119303429 (vermelho só no `cargo audit`: advisories do `lettre` de 09/12, anteriores ao plano; corrigido na E1) | 49119303382 (sem implantar: só docs) | — |
| E1 | `fix/flow-permissions-sem-envenenamento` `d857fcfc`, `52ed1a7c` (lettre 0.11.26), `dab79133` (teste do dublê), `e904f000` (log único por carga) | `5d4e3bad` | 49122031098 ✅ | 49122031164 ✅ | `v0.2.5-beta.22` |
| E2 | `fix/tenant-config-cache-coalescencia` `05caa745` | `53870480` | 49123737986 ✅ | 49123738009 ✅ | `v0.2.5-beta.23` |
| E3 | `fix/worker-catalogos-coalescencia` `0cdab76c` | `c75b14ad` | 49126239000 ✅ | 49126238926 ✅ | `v0.2.5-beta.24` |

Achados do code review: E1 — `warn!` repetido por requisição coalescida na
falha (corrigido: log dentro da carga, uma vez). CI da E1 — teste com dublê de
cache único (corrigido: cache por tenant/usuário) e `cargo audit` vermelho por
`lettre` (corrigido: 0.11.26). E2 e E3 — sem achados verificados.

**Fechamento (27/12/2026):** E1 a E3 mescladas na `dev`, com CI e deploy da dev verdes; os caches
estão descritos em `.context/docs/architecture.md`. O que o CI não cobre (comportamento sob carga
real) passa ao item X18 do plano `fechamento-completo-v2`.
