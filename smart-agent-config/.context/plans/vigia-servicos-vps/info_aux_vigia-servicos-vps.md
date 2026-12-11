# Documentação Auxiliar — Vigia dos serviços críticos do VPS

Sem libs externas: o vigia usa só a biblioteca padrão do Python 3.12 (servidor) e do
`ubuntu-latest` (CI). As fontes abaixo foram conferidas na própria máquina em 2026-12-10
(systemd 255.4, Docker 29.9.2), que é a referência mais fiel para o ambiente alvo.

## Serviços externos (ferramentas do host)

### systemd 255

- `systemctl show <unit> --property=LoadState,ActiveState,SubState,UnitFileState`: saída
  `chave=valor` por linha, código 0 mesmo para unit inexistente (`LoadState=not-found`).
- `ActiveState`: `active`, `inactive`, `failed`, `activating`, `deactivating`, `reloading`,
  `refreshing`. Service `Type=oneshot` sem `RemainAfterExit` fica `inactive` entre execuções.
- `UnitFileState`: `enabled`, `disabled`, `static`, `masked`… (`static` = sem `[Install]`,
  disparada por outra unit, caso do `roteador-continuidade.service`).
- `systemctl list-units --all --plain --no-legend --type=service,timer`: primeira coluna é o
  nome da unit (usado para expandir `actions.runner.*.service`).
- `systemctl reset-failed <unit>` limpa o estado `failed` sem iniciar a unit.
- Timer: `OnCalendar=*:2/5` dispara nos minutos 2, 7, 12… (conferido com
  `systemd-analyze calendar --iterations=3 '*:2/5'`); `Persistent=true` recupera disparo
  perdido com a máquina desligada; `OnBootSec=4min` cobre o boot.
- `systemd-analyze verify <arquivos>` valida sintaxe e a existência do `ExecStart`.

### Docker 29

- `docker ps -a --format '{{.Names}}\t{{.State}}\t{{.Status}}\t{{.Label "com.docker.compose.project"}}'`
- `State`: `running`, `exited`, `restarting`, `dead`, `created`, `paused`. O healthcheck aparece
  no `Status` como `(healthy)`/`(unhealthy)`/`(health: starting)`; saída como `Exited (N) …`.

### Continuidade (interno, `.claude/hooks/continuidade.py`)

- `estado_travado()` (trava do SO no `estado.json`), `avisar(estado, cfg, cwd, texto)` (aviso
  injetado na próxima mensagem/`SessionStart` das sessões com o mesmo `cwd`, log e journal) e
  `ler_estado()["ultima_verificacao"]`.
- Sessões em `limite`/`retomando` já estão na fila de retomada; a continuidade não trata
  arquivos de execução, só sessões (o `SessionStart` lista as execuções pendentes).

## Notas gerais

- Sem rede no ciclo, sem chamada de API, sem segredo lido ou gravado.
