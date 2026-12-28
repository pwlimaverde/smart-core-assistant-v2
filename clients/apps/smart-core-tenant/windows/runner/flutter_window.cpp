#include "flutter_window.h"

#include <flutter/standard_method_codec.h>
#include <shellapi.h>
#include <windowsx.h>

#include <optional>

#include "flutter/generated_plugin_registrant.h"
#include "instancia_unica.h"

namespace {

// Recado deste processo para o que o Velopack abre depois de atualizar: "a
// janela estava oculta". Vai pelo ambiente, que o Update.exe repassa ao app.
constexpr wchar_t kEnvIniciarOculto[] = L"SMARTCORE_INICIAR_OCULTO";

// Lê o recado e o apaga: vale para uma abertura só e não vaza para os
// processos que o app abrir.
bool ConsumirIniciarOculto() {
  wchar_t valor[2];
  const DWORD tamanho =
      ::GetEnvironmentVariableW(kEnvIniciarOculto, valor, ARRAYSIZE(valor));
  ::SetEnvironmentVariableW(kEnvIniciarOculto, nullptr);
  return tamanho == 1 && valor[0] == L'1';
}

}  // namespace

FlutterWindow::FlutterWindow(const flutter::DartProject& project,
                             bool com_bandeja)
    : project_(project), com_bandeja_(com_bandeja) {}

FlutterWindow::~FlutterWindow() {}

bool FlutterWindow::OnCreate() {
  if (!Win32Window::OnCreate()) {
    return false;
  }

  RECT frame = GetClientArea();

  // The size here must match the window dimensions to avoid unnecessary surface
  // creation / destruction in the startup path.
  flutter_controller_ = std::make_unique<flutter::FlutterViewController>(
      frame.right - frame.left, frame.bottom - frame.top, project_);
  // Ensure that basic setup of the controller was successful.
  if (!flutter_controller_->engine() || !flutter_controller_->view()) {
    return false;
  }
  RegisterPlugins(flutter_controller_->engine());
  RegistrarCanalDaJanela();
  ortografia_ = std::make_unique<CorretorOrtografico>(
      GetHandle(), flutter_controller_->engine()->messenger());
  SetChildContent(flutter_controller_->view()->GetNativeWindow());

  if (com_bandeja_) {
    HWND janela = GetHandle();
    bandeja_.Adicionar(janela);
    iniciar_oculto_ = ConsumirIniciarOculto();
    // "TaskbarCreated": o Explorer reiniciou e o ícone precisa voltar.
    msg_taskbar_created_ = ::RegisterWindowMessageW(L"TaskbarCreated");
    // Defesa barata caso o app rode elevado: sem o filtro, o UIPI barra as
    // mensagens vindas do Explorer e da 2ª instância.
    ::ChangeWindowMessageFilterEx(janela, msg_taskbar_created_, MSGFLT_ALLOW,
                                  nullptr);
    ::ChangeWindowMessageFilterEx(janela, MensagemMostrarJanela(),
                                  MSGFLT_ALLOW, nullptr);
    ::ChangeWindowMessageFilterEx(janela, kMensagemBandeja, MSGFLT_ALLOW,
                                  nullptr);
  }

  flutter_controller_->engine()->SetNextFrameCallback([&]() {
    // Sem o ícone na bandeja, a janela aparece mesmo assim: oculta, o app
    // ficaria inalcançável.
    if (!iniciar_oculto_ || !bandeja_.Visivel()) {
      this->Show();
    }
    janela_pronta_ = true;
  });

  // Flutter can complete the first frame before the "show window" callback is
  // registered. The following call ensures a frame is pending to ensure the
  // window is shown. It is a no-op if the first frame hasn't completed yet.
  flutter_controller_->ForceRedraw();

  return true;
}

void FlutterWindow::OnDestroy() {
  // Ordem: ícone, canais (usam o messenger do engine) e só então o engine.
  bandeja_.Remover();
  ortografia_ = nullptr;
  canal_janela_ = nullptr;
  if (flutter_controller_) {
    flutter_controller_ = nullptr;
  }

  Win32Window::OnDestroy();
}

void FlutterWindow::RegistrarCanalDaJanela() {
  canal_janela_ =
      std::make_unique<flutter::MethodChannel<flutter::EncodableValue>>(
          flutter_controller_->engine()->messenger(), "smartcore/janela",
          &flutter::StandardMethodCodec::GetInstance());
  canal_janela_->SetMethodCallHandler(
      [this](const flutter::MethodCall<flutter::EncodableValue>& chamada,
             std::unique_ptr<flutter::MethodResult<flutter::EncodableValue>>
                 resultado) {
        const std::string& metodo = chamada.method_name();
        if (metodo == "mostrar") {
          // Clique na notificação: a conversa abre com a janela visível.
          MostrarJanela();
          resultado->Success();
        } else if (metodo == "removerIcone") {
          // Antes do updateAndRestart do Velopack, que sai por ExitProcess
          // sem passar pelo OnDestroy: evita o ícone fantasma. Com a janela
          // oculta, a versão nova também volta oculta.
          if (com_bandeja_ && GetHandle() && !::IsWindowVisible(GetHandle())) {
            ::SetEnvironmentVariableW(kEnvIniciarOculto, L"1");
          }
          bandeja_.Remover();
          resultado->Success();
        } else if (metodo == "adicionarIcone") {
          // A atualização falhou e o app segue aberto: o ícone volta.
          ::SetEnvironmentVariableW(kEnvIniciarOculto, nullptr);
          if (com_bandeja_ && GetHandle()) {
            bandeja_.Adicionar(GetHandle());
          }
          resultado->Success();
        } else {
          resultado->NotImplemented();
        }
      });
}

void FlutterWindow::MostrarJanela() {
  HWND janela = GetHandle();
  if (!janela || !janela_pronta_) {
    // Ainda subindo: a janela aparece sozinha no primeiro quadro.
    iniciar_oculto_ = false;
    return;
  }
  ::ShowWindow(janela, ::IsIconic(janela) ? SW_RESTORE : SW_SHOW);
  // Se o Windows negar o primeiro plano, o botão da barra pisca; a janela
  // fica visível de qualquer jeito.
  ::SetForegroundWindow(janela);
}

void FlutterWindow::Sair() {
  saindo_ = true;
  bandeja_.Remover();
  // DestroyWindow direto: não passa por WM_CLOSE, então nem o handler abaixo
  // nem o engine interceptam. WM_DESTROY -> OnDestroy -> PostQuitMessage
  // (SetQuitOnClose no main.cpp).
  if (HWND janela = GetHandle()) {
    ::DestroyWindow(janela);
  }
}

void FlutterWindow::TratarEventoDaBandeja(WPARAM wparam, LPARAM lparam) {
  // NOTIFYICON_VERSION_4: o evento vem em LOWORD(lparam) e o ponto do menu,
  // em coordenadas de tela, em wparam.
  switch (LOWORD(lparam)) {
    case NIN_SELECT:
    case NIN_KEYSELECT:
    case WM_LBUTTONDBLCLK:
      MostrarJanela();
      break;
    case WM_CONTEXTMENU: {
      const POINT ponto{GET_X_LPARAM(wparam), GET_Y_LPARAM(wparam)};
      const UINT comando = bandeja_.MostrarMenu(ponto);
      if (comando == kComandoAbrir) {
        MostrarJanela();
      } else if (comando == kComandoSair) {
        Sair();
      }
      break;
    }
  }
}

LRESULT
FlutterWindow::MessageHandler(HWND hwnd, UINT const message,
                              WPARAM const wparam,
                              LPARAM const lparam) noexcept {
  // Antes do engine: desde o Flutter 3.10 o WindowsLifecycleManager intercepta
  // o WM_CLOSE da última janela e encerra o app. Aqui o X só oculta — e só
  // com o ícone na bandeja; sem ele (Explorer fora, atualização em curso) o
  // fechar encerra como antes, para o app nunca ficar inalcançável.
  if (com_bandeja_) {
    if (message == WM_CLOSE && !saindo_ && bandeja_.Visivel()) {
      ::ShowWindow(hwnd, SW_HIDE);
      return 0;
    }
    if (message == kMensagemBandeja) {
      // Sair() destrói a janela aqui dentro: nada depois disto pode usar o
      // controller.
      TratarEventoDaBandeja(wparam, lparam);
      return 0;
    }
    if (msg_taskbar_created_ != 0 && message == msg_taskbar_created_) {
      bandeja_.ReRegistrar();
      return 0;
    }
    if (message == MensagemMostrarJanela()) {
      // A pessoa abriu o app de novo: a 2ª instância pediu para mostrar.
      MostrarJanela();
      return 0;
    }
  }

  if (message == kMensagemOrtografia) {
    if (ortografia_) {
      ortografia_->Entregar();
    }
    return 0;
  }

  // Give Flutter, including plugins, an opportunity to handle window messages.
  if (flutter_controller_) {
    std::optional<LRESULT> result =
        flutter_controller_->HandleTopLevelWindowProc(hwnd, message, wparam,
                                                      lparam);
    if (result) {
      return *result;
    }
  }

  switch (message) {
    case WM_FONTCHANGE:
      flutter_controller_->engine()->ReloadSystemFonts();
      break;
  }

  return Win32Window::MessageHandler(hwnd, message, wparam, lparam);
}
