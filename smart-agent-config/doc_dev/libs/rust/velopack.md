# Velopack (auto-update do app Windows)

- **Versão Recomendada:** 1.2.0
- **Status de Atualização:** ✅ ATUALIZADA
- **Última Verificação:** 2026-12-08
- **Propósito no Projeto:** instalação, hooks de ciclo de vida e auto-update do app
  `clients/apps/smart-core-tenant` no Windows. A crate é usada pelo plugin vendorizado
  `clients/plugins/velopack_flutter` (ponte via `flutter_rust_bridge`); `VelopackApp::build().run()`
  fica em `clients/plugins/velopack_flutter/rust/src/api/velopack.rs`.
- **Documentação Oficial:** https://docs.velopack.io e https://github.com/velopack/velopack
  (`src/lib-rust`)
- **Fontes desta página:** `src/lib-rust/src/app.rs` e `src/lib-rust/src/constants.rs` (branch
  develop, consultados em 2026-12-08), docs.velopack.io/integrating/hooks e
  docs.velopack.io/packaging/operating-systems/windows.

---

## Constantes (verbatim)

```rust
pub const HOOK_ENV_FIRSTRUN: &str = "VELOPACK_FIRSTRUN";
pub const HOOK_ENV_DEBUG: &str = "VELOPACK_DEBUG";
pub const HOOK_ENV_RESTART: &str = "VELOPACK_RESTART";
pub const HOOK_CLI_INSTALL: &str = "--veloapp-install";
pub const HOOK_CLI_UPDATED: &str = "--veloapp-updated";
pub const HOOK_CLI_OBSOLETE: &str = "--veloapp-obsolete";
pub const HOOK_CLI_UNINSTALL: &str = "--veloapp-uninstall";
```

## Hooks de linha de comando

`run()` só os testa quando há **pelo menos dois argumentos** (o hook e a versão) e compara o
primeiro em minúsculas.

| Hook | Quando roda | Prazo |
|---|---|---|
| `--veloapp-install {versão}` | depois da extração | 30 s |
| `--veloapp-obsolete {versão}` | na versão antiga, antes do update | 15 s |
| `--veloapp-updated {versão}` | na versão nova, depois do update | 15 s |
| `--veloapp-uninstall {versão}` | antes da desinstalação | 30 s |

- `call_fast_hook` executa o callback (se registrado e se a versão fizer parse) e **chama
  `exit(0)` sempre**, mesmo sem callback, exceto com `VELOPACK_DEBUG` definido. App que não sai no
  prazo é morto. Hooks não podem mostrar UI.
- No projeto, a instância única do runner (`main.cpp`) deixa passar os argumentos `--veloapp-*`
  sem procurar a 1ª instância.

## Hooks de ambiente

- `VELOPACK_FIRSTRUN`: primeira execução depois da instalação.
- `VELOPACK_RESTART`: reabertura pelo Velopack depois de um update; também suprime o auto-apply.
- As duas são lidas e **removidas** do ambiente do processo. Não encerram o app: são lançamentos
  normais e passam pela instância única como qualquer abertura.

## Aplicar update e reiniciar

- `UpdateManager::apply_updates_and_restart` (usado por `update_and_restart` no plugin) dispara o
  `Update.exe` esperando o PID e encerra o processo atual por dentro do Rust, via
  `std::process::exit` (no Windows, `ExitProcess`).
- Consequência: destrutores C++ do runner e `OnDestroy` **não rodam**, e não há garantia de
  `atexit`. Por isso o app remove o ícone da bandeja (canal `smartcore/janela`, método
  `removerIcone`) **antes** de chamar o update e o devolve (`adicionarIcone`) se o processo não
  sair: o plugin volta sem erro quando o feed não tem mais a versão (ver
  `clients/apps/smart-core-tenant/lib/platform/auto_update_native.dart`).

## Pasta travada e processos vivos

Pela doc de empacotamento Windows: o updater tenta renomear a pasta de instalação; se falhar, tenta
matar os processos que rodam a partir de `current`; se ainda estiver travada, lista os processos e
pergunta se mata ou aborta. Com o app vivo na bandeja, update ou desinstalação externos podem
matá-lo à força, e o ícone fica "fantasma" até o próximo hover.

---

## Histórico de atualizações

- **2026-12-08:** página criada a partir da coleta do plano `app-windows-bandeja` (versão 1.2.0 do
  `Cargo.lock` do plugin).
