#ifndef RUNNER_INSTANCIA_UNICA_H_
#define RUNNER_INSTANCIA_UNICA_H_

#include <windows.h>

#include <string>
#include <vector>

// Título da janela principal: a 2ª instância procura a 1ª por ele.
constexpr wchar_t kTituloDaJanela[] = L"Smart Core Tenant";

// Mensagem registrada que a 2ª instância posta para a 1ª mostrar a janela.
UINT MensagemMostrarJanela();

// true quando o processo foi aberto pelo Velopack para rodar um hook
// (--veloapp-install|updated|obsolete|uninstall). Esses processos encerram por
// dentro do Dart (exit(0)) e não podem ser barrados pela instância única.
bool EhHookDoVelopack(const std::vector<std::string>& argumentos);

// Garante um processo por instalação (o mutex leva um hash do caminho do exe:
// instalação real, a do teste e2e e um build local não se confundem).
class InstanciaUnica {
 public:
  InstanciaUnica() = default;
  ~InstanciaUnica();

  InstanciaUnica(const InstanciaUnica&) = delete;
  InstanciaUnica& operator=(const InstanciaUnica&) = delete;

  // true se este processo é a primeira instância. Com false, já avisou a
  // instância existente para mostrar a janela e o chamador deve encerrar.
  bool Adquirir();

 private:
  HANDLE mutex_ = nullptr;
};

#endif  // RUNNER_INSTANCIA_UNICA_H_
