#include "bandeja_do_sistema.h"

#include <shellapi.h>
#include <wchar.h>

#include "resource.h"

namespace {

// Identificador do ícone dentro da janela. Sem NIF_GUID de propósito: o GUID
// fica amarrado ao caminho do exe, e o Velopack troca a pasta a cada versão.
constexpr UINT kIdIcone = 1;

constexpr wchar_t kDica[] = L"Smart Core Tenant";

// O ícone pequeno no tamanho certo para o DPI da janela (16 px a 100%, 24 px a
// 150%...). LoadIconMetric faria o mesmo, mas só existe no comctl32 v6, que o
// manifesto do runner não declara — o exe nem abriria.
HICON CarregarIconePequeno(HWND janela) {
  const UINT dpi = janela ? ::GetDpiForWindow(janela) : 96;
  const int largura = ::GetSystemMetricsForDpi(SM_CXSMICON, dpi);
  const int altura = ::GetSystemMetricsForDpi(SM_CYSMICON, dpi);
  return static_cast<HICON>(::LoadImageW(
      ::GetModuleHandleW(nullptr), MAKEINTRESOURCEW(IDI_APP_ICON), IMAGE_ICON,
      largura, altura, LR_DEFAULTCOLOR));
}

}  // namespace

BandejaDoSistema::~BandejaDoSistema() {
  Remover();
}

NOTIFYICONDATAW BandejaDoSistema::Dados() const {
  NOTIFYICONDATAW dados{};
  dados.cbSize = sizeof(dados);
  dados.hWnd = janela_;
  dados.uID = kIdIcone;
  return dados;
}

bool BandejaDoSistema::Adicionar(HWND janela) {
  if (visivel_) {
    return true;
  }
  janela_ = janela;
  if (!icone_) {
    icone_ = CarregarIconePequeno(janela);
  }

  NOTIFYICONDATAW dados = Dados();
  dados.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
  dados.uCallbackMessage = kMensagemBandeja;
  dados.hIcon = icone_ ? icone_ : ::LoadIconW(nullptr, IDI_APPLICATION);
  wcscpy_s(dados.szTip, kDica);

  if (!::Shell_NotifyIconW(NIM_ADD, &dados)) {
    // Explorer ainda não subiu (início de sessão) ou ícone já existe. O
    // "TaskbarCreated" chama ReRegistrar quando a barra aparecer.
    ::OutputDebugStringW(L"bandeja: Shell_NotifyIconW(NIM_ADD) falhou\n");
    desejado_ = true;
    return false;
  }
  // A versão vale por NIM_ADD: precisa ser repetida a cada (re)registro.
  dados.uVersion = NOTIFYICON_VERSION_4;
  ::Shell_NotifyIconW(NIM_SETVERSION, &dados);
  desejado_ = true;
  visivel_ = true;
  return true;
}

void BandejaDoSistema::Remover() {
  if (visivel_ && janela_) {
    NOTIFYICONDATAW dados = Dados();
    ::Shell_NotifyIconW(NIM_DELETE, &dados);
  }
  desejado_ = false;
  visivel_ = false;
  if (icone_) {
    ::DestroyIcon(icone_);
    icone_ = nullptr;
  }
}

void BandejaDoSistema::ReRegistrar() {
  if (!desejado_ || !janela_) {
    // O ícone foi retirado de propósito (saída, atualização): não volta.
    return;
  }
  // O Explorer também recria a barra quando a escala da tela muda: o ícone é
  // recarregado no DPI atual para não ficar borrado.
  visivel_ = false;
  if (icone_) {
    ::DestroyIcon(icone_);
    icone_ = nullptr;
  }
  Adicionar(janela_);
}

UINT BandejaDoSistema::MostrarMenu(POINT ponto) {
  if (!janela_) {
    return 0;
  }
  HMENU menu = ::CreatePopupMenu();
  if (!menu) {
    return 0;
  }
  ::AppendMenuW(menu, MF_STRING, kComandoAbrir, L"Abrir Smart Core Tenant");
  ::AppendMenuW(menu, MF_SEPARATOR, 0, nullptr);
  ::AppendMenuW(menu, MF_STRING, kComandoSair, L"Sair");
  // Item padrão em negrito: o mesmo que o clique simples faz.
  ::SetMenuDefaultItem(menu, kComandoAbrir, FALSE);

  // Sem a janela em primeiro plano o menu não fecha ao clicar fora; o WM_NULL
  // depois evita que a segunda abertura feche sozinha (Remarks do
  // TrackPopupMenu).
  ::SetForegroundWindow(janela_);
  const UINT alinhamento = ::GetSystemMetrics(SM_MENUDROPALIGNMENT)
                               ? TPM_RIGHTALIGN
                               : TPM_LEFTALIGN;
  const UINT comando = static_cast<UINT>(::TrackPopupMenu(
      menu,
      TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY | TPM_BOTTOMALIGN |
          alinhamento,
      ponto.x, ponto.y, 0, janela_, nullptr));
  ::PostMessageW(janela_, WM_NULL, 0, 0);
  ::DestroyMenu(menu);

  if (comando == 0 && visivel_) {
    // Menu cancelado (Esc): o foco do teclado volta para o ícone.
    NOTIFYICONDATAW dados = Dados();
    ::Shell_NotifyIconW(NIM_SETFOCUS, &dados);
  }
  return comando;
}
