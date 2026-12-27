---
type: plan
name: "Vigia dos serviços críticos do VPS"
planSlug: vigia-servicos-vps
description: "Monitoramento contínuo de baixo custo (timer systemd a cada 5 min, sem chamada de API) que reinicia units críticas caídas (continuidade, claude-rc, docker, runner) com limite de 3 reinícios por hora, só registra containers unhealthy/exited/restarting e avisa execuções ponta a ponta paradas há mais de 30 min pelo canal da continuidade existente, sem criar segundo retomador."
summary: "F1 vigia.py (units, containers, execuções) + testes unittest; F2 units smartcore-vigia.service/.timer + instalador com systemd-analyze verify; F3 CI agent-config roda os testes; F4 instalação no VPS e verificação no journal; F5 docs (tooling.md, CLAUDE.md)."
status: done
progress: 100
prevc_scale: SMALL
generated: "2026-12-10"
scaffoldVersion: "2.0.0"
agents:
  - type: "devops-specialist"
    role: "vigia.py, units systemd, instalador, CI e instalação no VPS"
  - type: "code-reviewer"
    role: "Revisão do diff antes do merge na dev"
phases:
  - id: "phase-p"
    name: "Planning"
    prevc: "P"
    agent: "devops-specialist"
    status: "completed"
  - id: "phase-e"
    name: "Execution"
    prevc: "E"
    agent: "devops-specialist"
    status: "completed"
  - id: "phase-v"
    name: "Validation"
    prevc: "V"
    agent: "devops-specialist"
    status: "completed"
---

# Vigia dos serviços críticos do VPS

> Pedido do dono (2026-12-10): "fique monitorando com um time para reiniciar o serviço caso
> pare por algum motivo".

## Artefatos detalhados

- **Plano completo**: `.context/plans/vigia-servicos-vps/plano_completo_vigia-servicos-vps.md`
- **Documentação auxiliar** (systemd, docker ps, continuidade): `.context/plans/vigia-servicos-vps/info_aux_vigia-servicos-vps.md`

## Decisão

Um vigia local (`scripts/continuidade/vigia.py`, só biblioteca padrão) disparado por
`smartcore-vigia.timer` a cada 5 min. Ele reinicia apenas units do systemd. Containers só
geram registro. Execuções paradas geram aviso pelo `continuidade.avisar`. A retomada de
conversa continua exclusiva do `roteador-continuidade`, porque um segundo retomador
escrevendo no mesmo transcript já causou perda de mensagens.

Estado da execução: `python3 .claude/hooks/execucao.py status vigia-servicos-vps`.

**Fechamento (27/12/2026):** mesclado na `dev`; no servidor o `smartcore-vigia.timer` está ativo,
com as units em ok, e o `vigia.py` instalado é idêntico ao do repositório.
