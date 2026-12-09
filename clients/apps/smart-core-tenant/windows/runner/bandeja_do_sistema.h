#ifndef RUNNER_BANDEJA_DO_SISTEMA_H_
#define RUNNER_BANDEJA_DO_SISTEMA_H_

#include <windows.h>

// Mensagem que o Explorer manda para a janela quando o ícone recebe um evento
// (clique, teclado, menu de contexto).
constexpr UINT kMensagemBandeja = WM_APP + 1;

// Comandos do menu de contexto do ícone.
constexpr UINT kComandoAbrir = 1;
constexpr UINT kComandoSair = 2;

// O ícone do app na área de notificação (ao lado do relógio).
//
// Usa NOTIFYICON_VERSION_4: os eventos chegam em LOWORD(lparam) (NIN_SELECT,
// NIN_KEYSELECT, WM_CONTEXTMENU...) e as coordenadas do menu em wparam.
class BandejaDoSistema {
 public:
  BandejaDoSistema() = default;
  ~BandejaDoSistema();

  BandejaDoSistema(const BandejaDoSistema&) = delete;
  BandejaDoSistema& operator=(const BandejaDoSistema&) = delete;

  // Põe o ícone na bandeja, ligado a |janela|. Sem efeito se já está lá.
  bool Adicionar(HWND janela);

  // Tira o ícone da bandeja. Idempotente.
  void Remover();

  // O Explorer reiniciou (mensagem "TaskbarCreated") e esqueceu os ícones:
  // adiciona de novo, se o ícone estava ativo.
  void ReRegistrar();

  // Mostra o menu do clique direito em |ponto| (coordenadas de tela) e
  // devolve o comando escolhido (kComandoAbrir, kComandoSair) ou 0.
  UINT MostrarMenu(POINT ponto);

 private:
  NOTIFYICONDATAW Dados() const;

  HWND janela_ = nullptr;
  HICON icone_ = nullptr;
  bool adicionado_ = false;
};

#endif  // RUNNER_BANDEJA_DO_SISTEMA_H_
