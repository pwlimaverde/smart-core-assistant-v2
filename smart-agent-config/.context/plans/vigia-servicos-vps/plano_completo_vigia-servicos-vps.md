# Plano completo — Vigia dos serviços críticos do VPS

## Contexto

Há execuções longas delegadas a subagentes em background (ex.: fotos de perfil e beta do app
Windows), que podem parar por limite de uso, queda de sessão ou falha. Os serviços dos quais
elas dependem: `roteador-continuidade.timer`/`.service`, `claude-rc.service` (Remote Control),
`docker.service`, o runner do GitHub (`actions.runner.*.service`) e os containers de prod e dev.

## Correções aplicadas ao pedido original

1. O `roteador-continuidade.service` é `oneshot`: `inactive` é o estado saudável. Reiniciá-lo
   dispararia uma verificação fora de hora, e uma retomada pode durar horas. Em `failed` o
   vigia faz só `reset-failed`, e o timer o roda de novo.
2. Unit `disabled`/`masked` foi desligada de propósito: o vigia registra e não religa.
3. A continuidade não trata arquivos de execução, só sessões (`StopFailure` → `limite` → `claude -p
   --resume`). Por isso o vigia não força retomada: forçar `limite` numa sessão viva duplicaria
   a escrita no transcript, a causa conhecida de perda de mensagens. Ele usa o canal de aviso
   já existente (`continuidade.avisar`).
4. Progresso de execução não é só o `atualizado_em`: um subagente esperando CI longo não
   grava passo. Vale o mais recente entre `atualizado_em` e o mtime dos transcripts da sessão
   e do subagente registrados.
5. O espelho `/opt/smartcore/ops/smart-core-assistant-v2` muda de branch durante as tarefas.
   A unit roda uma cópia em `/usr/local/lib/smartcore-vigia/vigia.py`. Do espelho ela só usa o
   `continuidade.py` e os estados de execução, que existem em qualquer branch.

## Fases

### F1 — `scripts/continuidade/vigia.py` + `test_vigia.py`

- Units: `decidir_unidade` → ok | reiniciar | reset_failed | transitorio | desligada | ausente.
  Limite de 3 reinícios por unit em janela deslizante de 1 h; o limite é registrado uma vez
  por hora. Pausa por arquivo `/var/lib/smartcore-vigia/pausado`.
- Containers (`smart-core*`, `releases-stack`): `unhealthy`, `restarting`, `dead` e
  `exited(≠0)` são registrados quando aparecem e quando normalizam. Nenhum comando além de
  `docker ps`.
- Execuções: `em_andamento` parada há mais de 30 min gera um aviso por parada, relembrado a
  cada 6 h. Se a sessão já está em `limite`/`retomando`, o caso fica `coberta`.
- `continuidade_atrasada`: `ultima_verificacao` da continuidade com mais de 20 min.
- Testes unittest sem rede: sistema falso para systemctl/docker e continuidade real com estado
  em diretório temporário.

**Observabilidade & Auditoria**: eventos JSONL em `/var/lib/smartcore-vigia/log.jsonl` (600,
rotação 1 MB) e uma linha por evento e por ciclo no journal (`journalctl -u smartcore-vigia`).
`status.txt` traz o resumo do último ciclo. Não há `audit_log` de banco: o vigia não toca estado
de tenant. Sanitização: não lê `.env` nem segredo. O log guarda nome de unit/container, estado e
slug; o texto do aviso reaproveita campos do `execucao.py`, que já vêm mascarados.

### F2 — Units e instalador

`smartcore-vigia.service` (oneshot, root, `TimeoutStartSec=10min`) e `smartcore-vigia.timer`
(`*:2/5`, `OnBootSec=4min`, `Persistent=true`). `instalar-vigia-vps.sh` valida com py_compile,
testes, ciclo seco e `systemd-analyze verify`, faz backup e instala.

### F3 — CI

Passo novo no job `agent-config`: `python3 -m unittest discover -s scripts/continuidade -p 'test_*.py'`.

### F4 — Instalação e verificação no VPS (root, fora do pipeline de prod)

Rodar o instalador a partir do worktree da `dev` mesclada. Conferir `list-timers`, o primeiro
ciclo no journal e que nenhuma unit saudável foi reiniciada (sem evento `unit_reiniciada`).

### F5 — Documentação

`tooling.md` (seção "Vigia dos serviços críticos do VPS") e um item em `CLAUDE.md`.

## Critérios de aceite

- CI verde na branch e na `dev`; deploy da dev verde. Só ferramental muda, então é esperado
  `deploy_implantou: false`.
- Timer `active (waiting)`, primeiro ciclo `ciclo ok` no journal, sem reinício de unit saudável.
