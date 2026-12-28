#ifndef RUNNER_FLUTTER_WINDOW_H_
#define RUNNER_FLUTTER_WINDOW_H_

#include <flutter/dart_project.h>
#include <flutter/encodable_value.h>
#include <flutter/flutter_view_controller.h>
#include <flutter/method_channel.h>

#include <memory>

#include "bandeja_do_sistema.h"
#include "corretor_ortografico.h"
#include "win32_window.h"

// A window that does nothing but host a Flutter view.
//
// Com |com_bandeja|, o app vive na área de notificação: o X (ou Alt+F4) só
// oculta a janela e quem encerra é o "Sair" do menu do ícone. Sem ele (hooks do
// Velopack), o comportamento é o padrão do Flutter.
class FlutterWindow : public Win32Window {
 public:
  // Creates a new FlutterWindow hosting a Flutter view running |project|.
  FlutterWindow(const flutter::DartProject& project, bool com_bandeja);
  virtual ~FlutterWindow();

 protected:
  // Win32Window:
  bool OnCreate() override;
  void OnDestroy() override;
  LRESULT MessageHandler(HWND window, UINT const message, WPARAM const wparam,
                         LPARAM const lparam) noexcept override;

 private:
  // Traz a janela de volta (da bandeja ou minimizada) para a frente.
  void MostrarJanela();

  // Encerra o app de verdade: tira o ícone e destrói a janela.
  void Sair();

  // Eventos do ícone da bandeja (kMensagemBandeja).
  void TratarEventoDaBandeja(WPARAM wparam, LPARAM lparam);

  // Canal "smartcore/janela": mostrar, removerIcone, adicionarIcone.
  void RegistrarCanalDaJanela();

  // The project to run.
  flutter::DartProject project_;

  // The Flutter instance hosted by this window.
  std::unique_ptr<flutter::FlutterViewController> flutter_controller_;

  std::unique_ptr<flutter::MethodChannel<flutter::EncodableValue>>
      canal_janela_;

  std::unique_ptr<CorretorOrtografico> ortografia_;

  BandejaDoSistema bandeja_;
  const bool com_bandeja_;
  bool saindo_ = false;
  // O primeiro quadro já foi desenhado e a janela, mostrada (Show()). Antes
  // disso, mostrar exibiria uma janela vazia.
  bool janela_pronta_ = false;
  // O app foi reaberto por uma atualização feita com a janela oculta: volta só
  // na bandeja. Pedir a janela antes do primeiro quadro cancela.
  bool iniciar_oculto_ = false;
  UINT msg_taskbar_created_ = 0;
};

#endif  // RUNNER_FLUTTER_WINDOW_H_
